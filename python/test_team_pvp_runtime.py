"""Native team-mode previews, one-shot writes and independent settlements."""

from copy import deepcopy
import unittest
from unittest.mock import patch

import pvp_runtime as P
import task_feature as TF
import task_runner as TR
from test_daily_gift import GiftSession
from test_shop_queries import shop_fixture


class Game(GiftSession):
    def __init__(self, mode="arenateam"):
        super().__init__()
        self.mode = mode
        self.cli.codec, self.cli.frames = self.codec, []
        self.timestamp = 1793181600
        self.cli.now = lambda: self.timestamp
        self.bot.role = {"rid": 1, "srv_id": "own", "name": "Fixture"}
        self.bot.fight = self.fight
        self.name, self.info, self.challenge, self.settle, self.claim, _, _ = P.TEAM_MODES[mode]
        self.values = {code: shop_fixture(self.codec.recv[str(code)]) for code in P.READS}
        self.values[27220].update(tid=1, srv_id="own", team_name="Own", state=2,
                                 end_time=self.timestamp + 3600, count=2, is_sign=1)
        self.values[29000].update(state=1, end_time=self.timestamp + 3600, count=2)
        self.values[27221].update(tid=1, srv_id="own", rid=1, sid="own", team_name="Own", is_sign=1)
        self.values[27221]["arena_team_member"] = self.members(
            self.codec.recv["27221"][-2]["fields"], 1, "own")
        self.values[27220]["team_members"] = self.members(
            self.codec.recv["27220"][5]["fields"], 1, "own")
        self.values[29000]["team_members"] = self.members(
            self.codec.recv["29000"][4]["fields"], 1, "own")
        target = shop_fixture(self.codec.recv["27251"][0]["fields"])
        target.update(tid=2, srv_id="other", team_name="Other")
        target["team_members"] = deepcopy(self.values[27221]["arena_team_member"])
        for row in target["team_members"]:
            row.update(rid=row["rid"] + 10, sid="other", name="Opponent")
        self.values[27251]["rival_list"] = [target]
        self.match = shop_fixture(self.codec.recv["29016"])
        self.match.update(code=1, end_time=self.timestamp + 600, is_enter=0)
        self.match["atk_team_members"] = self.members(
            self.codec.recv["29016"][2]["fields"], 1, "own")
        self.match["def_team_members"] = self.members(
            self.codec.recv["29016"][3]["fields"], 11, "other")
        self.overrides, self.sent, self.settlements = {}, [], []
        self.finished, self.update, self.fresh_settlement = True, True, True
        self.result = 1
        self.challenge_count = 0
        self.fail_after_first = False

    @staticmethod
    def members(fields, first, sid):
        rows = []
        for index in range(3):
            row = shop_fixture(fields)
            row.update(rid=first + index, sid=sid, pos=index + 1)
            if "name" in row:
                row["name"] = "Fixture"
            if "team_partner" in row:
                row["team_partner"] = [shop_fixture(next(f["fields"] for f in fields if f["name"] == "team_partner"))]
            rows.append(row)
        return rows

    def send(self, command, values=None, **options):
        values = values or {}
        self.calls.append((command, deepcopy(values)))
        encoded = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], encoded)
        assert decoded == values and used == len(encoded)
        if command == self.challenge:
            self.challenge_count += 1
            reply = {"code": 1, "msg": ""}
            if self.fail_after_first and self.challenge_count > 1:
                reply = None
        elif command == 29016:
            reply = deepcopy(self.match)
        elif command == 29018:
            reply = None
        elif command == 27240:
            if self.update:
                self.values[27220]["is_sign"] = self.values[27221]["is_sign"] = 1
            reply = {"code": 1, "msg": ""}
        elif command == self.claim:
            if self.update:
                for row in self.values[self.info]["award_list"]:
                    if row["award_id"] == values["id"]:
                        row["status"] = 2
            reply = {"code": 1, "msg": "", "id": values["id"]}
            if command == 29031:
                reply["award_list"] = deepcopy(self.values[self.info]["award_list"])
        else:
            reply = deepcopy(self.values[command])
        self.on_send(command)
        if command in self.overrides:
            replacement = self.overrides[command]
            reply = replacement(reply) if callable(replacement) else deepcopy(replacement)
        self.cli.frames.append((command, deepcopy(reply)))
        return reply

    def fight(self, commands, **options):
        self.settlements.append(options)
        options["stop"]()
        if not self.finished:
            return None
        reply = shop_fixture(self.codec.recv[str(self.settle)])
        reply.update(result=self.result, win_count=2 if self.result == 1 else 0,
                     lose_count=0 if self.result == 1 else 2)
        if self.mode == "arenateam":
            reply.update(a_team_name="Own", b_team_name="Other",
                         a_team_members=deepcopy(self.values[27221]["arena_team_member"]),
                         b_team_members=deepcopy(self.values[27251]["rival_list"][0]["team_members"]))
        if self.update:
            self.values[self.info]["count"] -= 1
            if self.mode == "arenateam":
                self.values[self.info]["do_count"] += 1
        if self.fresh_settlement:
            self.cli.frames.append((self.settle, deepcopy(reply)))
        return reply

    def run(self, options=None, stop=None):
        return P.run_team_mode(self, self.mode, {"dry_run": False, "times": 1, **(options or {})},
                               lambda _: None, stop)

    def codes(self):
        return [code for code, _ in self.calls]


class TeamTests(unittest.TestCase):
    def test_preview_uses_only_base_state_and_reports_no_completed_battles(self):
        for mode in P.TEAM_MODES:
            game = Game(mode)
            result = game.run({"dry_run": True})
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.skipped)
            self.assertEqual(result.done, 0)
            self.assertEqual(game.codes(), [game.info])

    def test_missing_malformed_unknown_state_is_not_closed_or_success(self):
        for mode in P.TEAM_MODES:
            for reply in (None, {}, {"state": 0}, True, {"_trailing": 1}):
                game = Game(mode)
                game.overrides[game.info] = reply
                result = game.run()
                self.assertFalse(result.ok)
                self.assertFalse(result.idle)
                self.assertEqual(set(game.codes()), {game.info})
            game = Game(mode)
            game.values[game.info]["state"] = 5
            self.assertFalse(game.run().ok)

    def test_closed_states_do_not_match_or_challenge(self):
        for mode, states in (("arenateam", (0, 1, 3, 4)), ("arenamany", (0,))):
            for state in states:
                game = Game(mode)
                game.values[game.info]["state"] = state
                result = game.run()
                self.assertTrue(result.ok, result.detail)
                self.assertTrue(result.idle)
                self.assertEqual(result.done, 0)
                self.assertEqual(game.codes(), [game.info])

    def test_invalid_options_and_purchase_never_send_anything(self):
        for mode in P.TEAM_MODES:
            for options in ({"times": True}, {"times": -1}, {"times": 21},
                            {"buy": True}, {"buy": 1}, {"dry_run": 1}):
                game = Game(mode)
                self.assertFalse(game.run(options).ok)
                self.assertEqual(game.codes(), [])

    def test_full_settlement_and_independent_count_are_both_required(self):
        for mode in P.TEAM_MODES:
            game = Game(mode)
            with patch("whitelist.is_friend", return_value=(False, "")):
                result = game.run()
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, 1)
            self.assertEqual(result.replies[0]["fights"], 1)
            self.assertEqual(game.codes().count(game.challenge), 1)
            self.assertEqual(game.settlements[0]["combat_type"], 35 if mode == "arenateam" else 42)

    def test_loss_is_a_completed_participation_not_a_win(self):
        for mode in P.TEAM_MODES:
            game = Game(mode)
            game.result = 2
            with patch("whitelist.is_friend", return_value=(False, "")):
                result = game.run()
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.replies[0]["settlements"][0]["result"], 2)
            self.assertEqual(result.done, 1)

    def test_missing_ack_settlement_counter_and_stale_frame_never_rechallenge(self):
        for mode in P.TEAM_MODES:
            for failure in ("ack", "settlement", "counter", "stale"):
                game = Game(mode)
                if failure == "ack":
                    game.overrides[game.challenge] = None
                elif failure == "settlement":
                    game.finished = False
                elif failure == "counter":
                    game.update = False
                else:
                    game.fresh_settlement = False
                with patch("whitelist.is_friend", return_value=(False, "")):
                    result = game.run({"times": 2})
                self.assertFalse(result.ok, (mode, failure, result.detail))
                self.assertEqual(result.done, 0)
                self.assertEqual(game.codes().count(game.challenge), 1)

    def test_unknown_second_challenge_retains_first_confirmed_participation(self):
        for mode in P.TEAM_MODES:
            game = Game(mode)
            game.fail_after_first = True
            with patch("whitelist.is_friend", return_value=(False, "")):
                result = game.run({"times": 2})
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 1)
            self.assertEqual(game.codes().count(game.challenge), 2)

    def test_many_whitelist_checks_enemies_not_own_allies(self):
        game = Game("arenamany")
        def own_friend(**values):
            return values.get("rid") == 1, "own"
        with patch("whitelist.is_friend", side_effect=own_friend) as checked:
            result = game.run()
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(all(call.kwargs["rid"] >= 11 for call in checked.call_args_list))

    def test_protected_enemy_no_challenge_refresh_or_purchase(self):
        for mode in P.TEAM_MODES:
            game = Game(mode)
            with patch("whitelist.is_friend", return_value=(True, "protected")):
                result = game.run()
            self.assertFalse(result.ok)
            self.assertNotIn(game.challenge, game.codes())
            self.assertFalse({27250, 29017, 29030} & set(game.codes()))

    def test_excluded_lobby_can_refresh_once_but_is_never_challenged(self):
        game = Game("arenateam")
        game.values[27250] = shop_fixture(game.codec.recv["27250"])
        game.values[27250]["code"] = 1
        with patch("whitelist.is_friend", return_value=(False, "")):
            result = P.run_team_mode(
                game, "arenateam", {"dry_run": False, "times": 3, "refresh_empty": True},
                exclude_teams={(2, "other")})
        self.assertFalse(result.ok)
        self.assertEqual(game.codes().count(27250), 1)
        self.assertEqual(game.codes().count(27251), 2)
        self.assertNotIn(game.challenge, game.codes())
        self.assertEqual(game.values[27220]["count"], 2)

    def test_many_confirmation_is_sent_once_only_when_not_already_entered(self):
        for entered in (0, 1):
            game = Game("arenamany")
            game.match["is_enter"] = entered
            with patch("whitelist.is_friend", return_value=(False, "")):
                result = game.run()
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(game.codes().count(29018), 1 - entered)
            self.assertEqual(game.codes().count(29016), 1)

    def test_zero_attempts_no_match_sign_or_purchase(self):
        for mode in P.TEAM_MODES:
            game = Game(mode)
            game.values[game.info]["count"] = 0
            result = game.run()
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.idle)
            self.assertEqual(game.codes(), [game.info])

    def test_stop_socket_role_transport_day_changes_prevent_followups(self):
        for mode in P.TEAM_MODES:
            for kind in ("stop", "socket", "role", "transport", "day"):
                game, stopped = Game(mode), [False]
                def sent(command):
                    if kind == "stop":
                        stopped[0] = True
                    elif kind == "socket":
                        game.cli.sock = object()
                    elif kind == "role":
                        game.bot.role["rid"] += 100
                    elif kind == "transport":
                        game.cli._transport_err = "fixture"
                    else:
                        game.timestamp += 86400
                game.on_send = sent
                result = game.run(stop=lambda: stopped[0])
                self.assertFalse(result.ok)
                self.assertEqual(game.codes(), [game.info])

    def test_claim_needs_exact_id_and_independent_claimed_state(self):
        for mode in P.TEAM_MODES:
            for failure in (None, "id", "state", "ack"):
                game = Game(mode)
                game.values[game.info]["count"] = 0
                game.values[game.info]["award_list"] = [{"award_id": 1, "status": 1}]
                if failure == "id":
                    game.overrides[game.claim] = lambda reply: dict(reply, id=2)
                elif failure == "state":
                    game.update = False
                elif failure == "ack":
                    game.overrides[game.claim] = None
                result = game.run()
                self.assertEqual(result.ok, failure is None, result.detail)
                self.assertEqual(result.done, int(failure is None))
                self.assertEqual(game.codes().count(game.claim), 1)

    def test_closed_many_does_not_claim_but_team_display_can_claim(self):
        for mode in P.TEAM_MODES:
            game = Game(mode)
            game.values[game.info].update(state=0, award_list=[{"award_id": 1, "status": 1}])
            result = game.run()
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, int(mode == "arenateam"))

    def test_team_signup_only_on_own_leadership_and_independently_confirmed(self):
        for leader, update in ((True, True), (False, True), (True, False)):
            game = Game()
            game.values[27220]["is_sign"] = game.values[27221]["is_sign"] = 0
            if not leader:
                game.values[27221]["rid"] = 2
            game.update = update
            with patch("whitelist.is_friend", return_value=(False, "")):
                result = game.run()
            self.assertEqual(result.ok, leader and update, result.detail)
            self.assertEqual(game.codes().count(27240), int(leader))

    def test_duplicate_members_bad_awards_and_wrong_match_never_challenge(self):
        for mode in P.TEAM_MODES:
            game = Game(mode)
            game.values[game.info]["award_list"] = [{"award_id": 1, "status": 3}]
            self.assertFalse(game.run().ok)
            game = Game(mode)
            game.values[game.info]["team_members"][1]["rid"] = 1
            self.assertFalse(game.run().ok)
        game = Game("arenamany")
        game.match["atk_team_members"][0]["rid"] = 100
        self.assertFalse(game.run().ok)
        self.assertNotIn(29019, game.codes())

    def test_registered_factories_propagate_stop_and_frontend_names(self):
        tasks = TR.build_tasks()
        for mode in P.TEAM_MODES:
            game = Game(mode)
            with patch.object(TF, "make_r", return_value=game):
                result = tasks[mode].run(game.bot, {"params": {mode: {"dry_run": True}},
                                                  "log": lambda _: None})
            self.assertTrue(result.skipped)
            self.assertEqual(result.done, 0)
            self.assertEqual(tasks[mode].name, P.TEAM_MODES[mode][0])
            game.calls.clear()
            with patch.object(TF, "make_r", return_value=game):
                result = tasks[mode].run(game.bot, {"stop": lambda: True, "log": lambda _: None})
            self.assertFalse(result.ok)
            self.assertEqual(game.calls, [])

    def test_panel_and_compatibility_queries_never_start_many_matching(self):
        import panel_pvp
        import pvp_modes
        for query in (panel_pvp.fetch_arenamany, pvp_modes.fetch_arenamany):
            game = Game("arenamany")
            snap = query(game)
            self.assertTrue(snap["open"])
            self.assertEqual(snap["match"], {})
            self.assertEqual(game.codes(), [29000, 29025, 29026])

    def test_panel_missing_main_query_is_failure_not_empty_snapshot(self):
        import panel_pvp
        for mode, query in (("arenateam", panel_pvp.fetch_arenateam),
                            ("arenamany", panel_pvp.fetch_arenamany)):
            game = Game(mode)
            game.overrides[game.info] = None
            with self.assertRaises(ValueError):
                query(game)

    def test_compatibility_runner_reports_preview_as_zero_fights(self):
        import pvp_modes
        for mode, run in (("arenateam", pvp_modes.run_arenateam),
                          ("arenamany", pvp_modes.run_arenamany)):
            game = Game(mode)
            result = run(game, game.bot, log=lambda _: None)
            self.assertTrue(result["ok"])
            self.assertTrue(result["preview"])
            self.assertEqual(result["fights"], 0)
            self.assertEqual(game.codes(), [game.info])

    def test_battle_and_match_windows_not_accidentally_shortened_by_query_fastpath(self):
        self.assertTrue({27220, 27221, 27223, 27224, 27240, 27243, 27251,
                         27255, 29000, 29025, 29026, 29031} <= TF._SINGLE_REPLY_COMMANDS)
        self.assertFalse({27252, 29016, 29018, 29019} & TF._SINGLE_REPLY_COMMANDS)
        self.assertFalse({29016, 29018, 29019, 29030, 27240, 27252} & P.READS)

    def test_team_countdown_declines_normally_but_does_not_hide_other_changes(self):
        game = Game()
        before = deepcopy(game.values[27220])
        for difference, valid in ((0, True), (1, True), (5, True), (-1, False), (10, False)):
            after = dict(before, end_time=before["end_time"] - difference)
            self.assertEqual(P.team_countdown_matches(before, after, 3), valid)
        self.assertFalse(P.team_countdown_matches(before, dict(before, count=1), 3))

    def test_live_style_decrementing_team_countdown_allows_claim_not_reset(self):
        for reset in (False, True):
            game = Game()
            game.values[27220].update(count=0, award_list=[{"award_id": 1, "status": 1}])
            original, reads = game.send, [0]
            def send(command, values=None, **options):
                if command == 27220:
                    reads[0] += 1
                    game.values[27220]["end_time"] += 100 if reset and reads[0] == 2 else -1
                return original(command, values, **options)
            game.send = send
            result = game.run()
            self.assertEqual(result.ok, not reset, result.detail)
            self.assertEqual(game.codes().count(27224), int(not reset))

    def test_release_and_every_split_include_team_runtime_and_whitelist_helpers(self):
        import build_exe as B
        import build_release as R
        self.assertTrue({"pvp_runtime", "pvp_modes"} <= set(B.HIDDEN))
        self.assertTrue({"pvp_runtime.py", "pvp_modes.py"} <= set(R.RUNTIME))
        for row in R._split_plan(verbose=False):
            self.assertTrue({"pvp_runtime.py", "pvp_modes.py"} <= set(row["files"]))


class TeamGuiTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_main_worker_previews_both_modes_with_zero_completed_fights(self):
        game = Game()
        game.bot, self.bot.cli = self.bot, game.cli
        self.connect_fixture()
        settings, selected = deepcopy(self.window.params), self.window.checked_keys()
        options, finished = deepcopy(settings), []
        for mode in P.TEAM_MODES:
            options[mode] = {"dry_run": True}
        self.window.task_batch_finished.connect(lambda mode, rows: finished.append(rows))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(list(P.TEAM_MODES), action="run", params=options))
            self.spin(lambda: bool(finished))
        self.assertTrue(all(row.ok and row.skipped and row.done == 0 for row in finished[0].values()))
        self.assertEqual(self.window.params, settings)
        self.assertEqual(self.window.checked_keys(), selected)
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())

    def test_main_stop_during_query_never_matches_or_challenges(self):
        game = Game("arenamany")
        game.bot, self.bot.cli = self.bot, game.cli
        self.connect_fixture()
        finished = []
        self.window.task_batch_finished.connect(lambda mode, rows: finished.append(rows))
        game.on_send = lambda command: self.window.worker.stop() if command == 29000 else None
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(
                ["arenamany"], action="run", params={"arenamany": {"dry_run": False}}))
            self.spin(lambda: bool(finished))
        self.assertFalse(finished[0]["arenamany"].ok)
        self.assertEqual(game.codes(), [29000])
        self.assertFalse(self.window.worker.isRunning())


if __name__ == "__main__":
    unittest.main()
