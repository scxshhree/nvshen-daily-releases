"""Native fund states and read-only privilege shop, without saved accounts."""

from copy import deepcopy
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import daily_rewards_runtime as R
import task_config as TC
import task_feature as TF
import task_runner as TR
from test_daily_gift import GiftSession


class FundSession(GiftSession):
    def __init__(self, states=None):
        super().__init__()
        self.cli.codec = self.codec
        self.cli.now = lambda: 1793116800
        states = {101: 1} if states is None else states
        self.funds = {ident: {
            "id": ident, "status": status, "group_id": 3, "current_day": 6,
            "endtime": 1793289600} for ident, status in states.items()}
        self.market = {"list": [{"id": 1, "status": 0, "expire_time": 0}]}
        self.override = lambda command, values, reply: reply

    def send(self, command, values=None, **options):
        values = dict(values or {})
        self.calls.append((command, values))
        fields = self.codec.send[str(command)]
        body = self.codec.enc_fields(fields, values)
        parsed, used = self.codec.dec_fields(fields, body)
        assert parsed == values and used == len(body)
        self.on_send(command)
        if command == 24700:
            reply = {"ids": [{"id": ident, "status": row["status"], "show": 1}
                             for ident, row in self.funds.items()]}
        elif command == 24701:
            reply = deepcopy(self.funds[values["id"]])
        elif command == 24702:
            if self.update and self.ack.get("code") == 1:
                self.funds[values["id"]]["status"] = 2
            reply = deepcopy(self.ack)
        elif command == 24502:
            reply = deepcopy(self.market)
        else:
            raise AssertionError("No purchases or unrelated writes allowed")
        return deepcopy(self.override(command, values, reply))


class FundRewardTests(unittest.TestCase):
    def run_task(self, game, params=None, stop=None, key="fund"):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()[key].run(game.bot, {
                "params": {key: params}, "stop": stop, "log": lambda _: None})

    def codes(self, game):
        return [cmd for cmd, _ in game.calls]

    def test_ready_claim_requires_same_period_day_identity_and_fresh_claimed_status(self):
        game = FundSession()
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.codes(game), [24700, 24701, 24702, 24701, 24700])
        claim = next(row for row in result.replies if row["cmd"] == 24702)
        self.assertTrue(claim["confirmed"])
        self.assertEqual(claim["after"], dict(claim["before"], status=2))
        for record in result.replies:
            fields = game.codec.recv[str(record["cmd"])]
            body = game.codec.enc_fields(fields, record["reply"])
            self.assertEqual(game.codec.decode(record["cmd"], body), record["reply"])
        second = self.run_task(game)
        self.assertTrue(second.idle)
        self.assertEqual(self.codes(game).count(24702), 1)

    def test_unpurchased_claimed_and_monthcard_locked_states_never_claim(self):
        game = FundSession({101: 0, 102: 2, 103: 3})
        result = self.run_task(game)
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertNotIn(24702, self.codes(game))

    def test_empty_catalog_is_valid_but_missing_catalog_is_failure(self):
        game = FundSession({})
        self.assertTrue(self.run_task(game).idle)
        game.override = lambda *args: None
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertFalse(result.idle)

    def test_preview_and_zero_budget_do_not_claim_ready_funds(self):
        for params in ({"dry_run": True}, {"max_claim": 0}):
            game = FundSession()
            result = self.run_task(game, params)
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.skipped)
            self.assertIn("仍有 1 项可领", result.detail)
            self.assertNotIn(24702, self.codes(game))

    def test_budget_reports_remaining_ready_instead_of_claiming_all(self):
        game = FundSession({101: 1, 102: 1})
        result = self.run_task(game, {"max_claim": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertIn("仍有 1 项可领", result.detail)
        self.assertEqual([vals for cmd, vals in game.calls if cmd == 24702], [{"id": 101}])

    def test_invalid_options_stop_before_io(self):
        for params in ([], False, {"dry_run": 0}, {"dry_run": "false"},
                       {"max_claim": True}, {"max_claim": -1}, {"max_claim": 51},
                       {"max_claim": "5"}):
            game = FundSession()
            self.assertFalse(self.run_task(game, params).ok)
            self.assertEqual(game.calls, [])

    def test_bad_duplicate_or_bool_catalog_entries_never_query_details(self):
        row = {"id": 101, "status": 1, "show": 1}
        for value in ({}, {"ids": [row, row]}, {"ids": [dict(row, id=True)]},
                      {"ids": [dict(row, status=True)]}, {"ids": [dict(row, show=2)]},
                      {"ids": [dict(row, id=0)]}, {"ids": [dict(row, status=4)]},
                      {"ids": [], "_trailing": 0}, {"ids": [{"id": 101}]}):
            game = FundSession()
            game.override = lambda *args: value
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(self.codes(game), [24700])

    def test_invalid_details_never_claim_or_continue_to_later_funds(self):
        for change in ({"id": 102}, {"status": True}, {"group_id": 0},
                       {"current_day": 0}, {"endtime": 0}, {"status": 4},
                       {"_dec_err": "fixture"}, {"current_day": 65536}):
            game = FundSession({101: 1, 102: 1})
            game.override = lambda cmd, vals, reply: (
                dict(reply, **change) if cmd == 24701 else reply)
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(self.codes(game), [24700, 24701])

    def test_expired_ready_fund_is_not_submitted(self):
        game = FundSession()
        game.funds[101]["endtime"] = game.cli.now()
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertNotIn(24702, self.codes(game))

    def test_rejected_missing_corrupt_ack_stops_after_one_write(self):
        for ack in (None, {}, {"code": 0, "msg": ""}, {"code": True, "msg": ""},
                    {"code": 1, "msg": "", "_trailing": 0}):
            game = FundSession({101: 1, 102: 1})
            game.override = lambda cmd, vals, reply: ack if cmd == 24702 else reply
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.codes(game), [24700, 24701, 24702])

    def test_changed_cycle_day_or_identity_never_confirms_a_claim(self):
        for change in ({"id": 102}, {"group_id": 4}, {"current_day": 7},
                       {"endtime": 1793376000}, {"status": 1}):
            game = FundSession({101: 1, 102: 1})
            game.override = lambda cmd, vals, reply: (
                dict(reply, **change) if cmd == 24701 and 24702 in self.codes(game) else reply)
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.codes(game).count(24702), 1)

    def test_partial_confirmed_work_is_retained_when_second_write_is_unknown(self):
        game = FundSession({101: 1, 102: 1, 103: 1})
        game.override = lambda cmd, vals, reply: (
            None if cmd == 24702 and vals["id"] == 102 else reply)
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.codes(game).count(24702), 2)
        self.assertNotIn((24701, {"id": 103}), game.calls)
        self.assertEqual(sum(row["confirmed"] for row in result.replies), 1)

    def test_send_exception_retains_attempt_and_does_not_retry(self):
        game = FundSession({101: 1, 102: 1})
        def sent(command):
            if command == 24702:
                raise OSError("fixture")
        game.on_send = sent
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.replies[-1]["cmd"], 24702)
        self.assertIsNone(result.replies[-1]["reply"])
        self.assertEqual(self.codes(game).count(24702), 1)

    def test_prestop_and_transport_failure_send_nothing(self):
        game = FundSession()
        self.assertFalse(self.run_task(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])
        game.cli._transport_err = "fixture"
        self.assertFalse(self.run_task(game).ok)
        self.assertEqual(game.calls, [])

    def test_stop_and_session_changes_after_detail_block_the_write(self):
        for change in ("stop", "client", "bot", "socket", "role", "transport"):
            game, stopped = FundSession(), [False]
            def sent(command):
                if command != 24701:
                    return
                if change == "stop":
                    stopped[0] = True
                elif change == "client":
                    game.cli = SimpleNamespace(sock=object())
                elif change == "bot":
                    game.bot.cli = SimpleNamespace(sock=object())
                elif change == "socket":
                    game.cli.sock = object()
                elif change == "role":
                    game.bot.role["rid"] = 2
                else:
                    game.cli._transport_err = "fixture"
            game.on_send = sent
            result = self.run_task(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok)
            self.assertNotIn(24702, self.codes(game))

    def test_privilege_market_is_readonly_even_for_purchased_products(self):
        for status in (0, 1):
            game = FundSession()
            game.market["list"][0]["status"] = status
            result = self.run_task(game, key="vipgift")
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.idle)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.codes(game), [24502])

    def test_privilege_empty_list_is_valid_but_bad_rows_fail(self):
        for market in ({"list": []}, {"list": [{"id": 1, "status": True, "expire_time": 0}]},
                       {"list": [{"id": 1, "status": 2, "expire_time": 0}]},
                       {"list": [{"id": 1, "status": 0}]}, None):
            game = FundSession()
            game.market = market
            result = self.run_task(game, key="vipgift")
            self.assertEqual(result.ok, market == {"list": []})
            self.assertEqual(self.codes(game), [24502])

    def test_task_names_keys_settings_and_defaults_remain_consistent(self):
        catalog = TR.build_tasks()
        self.assertEqual(catalog["vipgift"].name, "特權商城")
        self.assertEqual(TC.TASK_PARAMS["vipgift"]["title"], "特權商城")
        self.assertNotIn("24503", TR.PROTO_DESC["vipgift"])
        self.assertTrue(catalog["vipgift"].default)
        self.assertTrue(catalog["fund"].default)


class FundGuardTests(unittest.TestCase):
    def setUp(self):
        import sys
        from pathlib import Path
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from run_login_rewards_session import FundRewardGuard
        self.guard_class = FundRewardGuard
        self.game = FundSession()
        self.client = self.game.cli
        self.client.frames = [
            (24700, {"ids": [{"id": 101, "status": 1, "show": 1}]}),
            (24701, deepcopy(self.game.funds[101]))]
        self.body = self.game.codec.enc_fields(self.game.codec.send["24702"], {"id": 101})

    def test_only_fresh_ready_claim_can_be_reserved_once(self):
        guard = self.guard_class(True, 5)
        guard.check(self.client, 24702, self.body)
        self.assertEqual(guard.sent, {(24702, 101)})
        with self.assertRaises(PermissionError):
            guard.check(self.client, 24702, self.body)

    def test_preview_zero_budget_and_purchase_commands_are_blocked(self):
        for execute, budget, command in ((False, 5, 24702), (True, 0, 24702),
                                         (True, 5, 24501), (True, 5, 21016)):
            guard = self.guard_class(execute, budget)
            with self.assertRaises(PermissionError):
                guard.check(self.client, command, self.body)
            self.assertEqual(guard.sent, set())

    def test_bad_latest_detail_never_falls_back_to_earlier_ready_state(self):
        for value in (None, {}, dict(self.game.funds[101], status=0),
                      dict(self.game.funds[101], id=102),
                      dict(self.game.funds[101], endtime=self.client.now())):
            self.client.frames = self.client.frames[:2] + [(24701, value)]
            guard = self.guard_class(True, 5)
            with self.assertRaises((PermissionError, ValueError)):
                guard.check(self.client, 24702, self.body)
            self.assertEqual(guard.sent, set())

    def test_claim_requires_catalog_membership_and_complete_body(self):
        guard = self.guard_class(True, 5)
        with self.assertRaises(PermissionError):
            guard.check(self.client, 24702, self.body + b"\0")
        self.client.frames.append((24700, {"ids": []}))
        with self.assertRaises(PermissionError):
            guard.check(self.client, 24702, self.body)
        self.assertEqual(guard.sent, set())

    def test_bound_socket_change_blocks_next_fund(self):
        guard = self.guard_class(True, 5)
        guard.check(self.client, 24702, self.body)
        self.client.sock = object()
        detail = dict(self.game.funds[101], id=102)
        self.client.frames.extend([
            (24700, {"ids": [{"id": 102, "status": 1, "show": 1}]}), (24701, detail)])
        body = self.game.codec.enc_fields(self.game.codec.send["24702"], {"id": 102})
        with self.assertRaises(PermissionError):
            guard.check(self.client, 24702, body)
        self.assertEqual(guard.sent, {(24702, 101)})


class FundMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_actual_main_claims_only_ready_fund_then_reruns_without_new_claim(self):
        game = FundSession()
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        selection = self.window.checked_keys()
        results = []
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["vipgift", "fund"], action="run"))
            self.spin(lambda: len(results) == 1)
            self.assertTrue(results[0]["vipgift"].idle)
            self.assertEqual(results[0]["fund"].done, 1)
            self.assertTrue(self.window._start_worker(["vipgift", "fund"], action="run"))
            self.spin(lambda: len(results) == 2)
        self.assertTrue(results[1]["fund"].idle)
        self.assertEqual(sum(cmd == 24702 for cmd, _ in game.calls), 1)
        self.assertEqual(self.window.checked_keys(), selection)
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())
        self.bot.close.assert_not_called()


if __name__ == "__main__":
    unittest.main()
