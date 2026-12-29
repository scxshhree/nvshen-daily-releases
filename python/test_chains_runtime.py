"""Collection regressions with deterministic replies and no saved-account access."""

import copy
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import modes_new as MN
import task_runner as TR


class FakeBot:
    def __init__(self, replies):
        self.replies = {cmd: iter(values) for cmd, values in replies.items()}
        self.calls = []
        self.log = lambda text: None
        self.role = {"rid": 7, "srv_id": "test"}
        self.cli = SimpleNamespace(now=lambda: 100)

    def ask(self, cmd, values, **kwargs):
        self.calls.append((cmd, values))
        data = next(self.replies[cmd])
        if isinstance(data, Exception):
            raise data
        return [] if data is None else [(cmd, copy.deepcopy(data))]


def heaven(flag=1):
    return {"chapter_info": [{"id": 1, "award_info": [{"id": 1, "flag": flag}]}]}


def friend(present=0, draw=1, count=1):
    return {"present_count": count, "draw_count": count, "friend_list": [
        {"rid": 2, "srv_id": "friend", "is_present": present, "is_draw": draw}]}


def box(rid=0, sid="", order=1):
    return {"result": 1, "status": 1, "end_time": 200, "guild_war_box": [
        {"order": order, "rid": rid, "sid": sid,
         "item_id": 10 if rid else 0, "item_num": 50 if rid else 0}]}


def order(status=0, level=1, period=2):
    return {"lev": level, "period": period, "list": [
        {"id": 1, "award_status": status, "rmb_award_status": 0}]}


class ChainsRuntimeTests(unittest.TestCase):
    def run_chain(self, name, replies, **kwargs):
        names = ("heaven_award", "elite", "planes", "guildwar", "elfin",
                 "endless", "friend")
        bot = FakeBot(replies)
        result = MN.run_all_result(bot, skip=[key for key in names if key != name],
                                   **kwargs)
        return result, bot

    def test_all_seven_valid_idle_checks(self):
        bot = FakeBot({
            25200: [{"chapter_info": []}],
            24900: [{"lev_reward": []}], 24952: [order(1)],
            28616: [order(1)], 24220: [box(rid=7, sid="test")],
            26500: [{"sprite_hatchs": []}],
            23903: [{"type": t, "id": 0, "status": 0, "max_id": 0,
                     "rewarded": []} for t in MN.ENDLESS_TYPES],
            13300: [friend(1, 0, 0), friend(1, 0, 0)],
        })
        result = MN.run_all_result(bot)
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(result.replies), 7)
        self.assertFalse(any(row["kind"] == "claim" for chain in result.replies
                             for row in chain["operations"]))

    def test_each_missing_reply_is_failure_not_idle(self):
        for name, cmd in (("heaven_award", 25200), ("elite", 24900),
                          ("planes", 28616), ("guildwar", 24220),
                          ("elfin", 26500), ("endless", 23903),
                          ("friend", 13300)):
            with self.subTest(name=name):
                result, bot = self.run_chain(name, {cmd: [None]})
                self.assertFalse(result.ok)
                self.assertFalse(result.idle)
                self.assertEqual(len(bot.calls), 1)

    def test_each_malformed_snapshot_blocks_mutation(self):
        for name, cmd in (("heaven_award", 25200), ("elite", 24900),
                          ("planes", 28616), ("guildwar", 24220),
                          ("elfin", 26500), ("endless", 23903),
                          ("friend", 13300)):
            with self.subTest(name=name):
                result, bot = self.run_chain(name, {cmd: [{}]})
                self.assertFalse(result.ok)
                self.assertEqual([cmd for cmd, _ in bot.calls], [cmd])

    def test_unrelated_notice_cannot_replace_missing_matching_reply(self):
        bot = SimpleNamespace(ask=lambda *a, **k: [(12741, {"code": 1})])
        with self.assertRaises(ValueError):
            MN._q(bot, 25200)

    def test_corrupt_matching_snapshot_is_failure(self):
        result, _ = self.run_chain("heaven_award", {
            25200: [dict(heaven(), _dec_err="truncated")]})
        self.assertFalse(result.ok)

    def test_heaven_independent_recheck(self):
        result, bot = self.run_chain("heaven_award", {
            25200: [heaven(), heaven(2)], 25215: [{"code": 1, "id": 1}]})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual([cmd for cmd, _ in bot.calls], [25200, 25215, 25200])

    def test_heaven_unchanged_state_is_failure(self):
        result, _ = self.run_chain("heaven_award", {
            25200: [heaven(), heaven()], 25215: [{"code": 1, "id": 1}]})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)

    def test_unknown_claim_stops_chain_without_replay(self):
        first = heaven()
        first["chapter_info"][0]["award_info"].append({"id": 2, "flag": 1})
        result, bot = self.run_chain("heaven_award", {
            25200: [first], 25215: [None]})
        self.assertFalse(result.ok)
        self.assertEqual([cmd for cmd, _ in bot.calls], [25200, 25215])

    def test_rejected_or_wrong_identity_does_not_recheck_or_replay(self):
        for reply in ({"code": 0, "id": 1}, {"code": 1, "id": 2},
                      {"code": True, "id": 1}):
            with self.subTest(reply=reply):
                result, bot = self.run_chain("heaven_award", {
                    25200: [heaven()], 25215: [reply]})
                self.assertFalse(result.ok)
                self.assertEqual(len(bot.calls), 2)

    def test_partial_success_survives_later_claim_failure(self):
        initial = heaven()
        initial["chapter_info"][0]["award_info"].append({"id": 2, "flag": 1})
        after = copy.deepcopy(initial)
        after["chapter_info"][0]["award_info"][0]["flag"] = 2
        result, bot = self.run_chain("heaven_award", {
            25200: [initial, after],
            25215: [{"code": 1, "id": 1}, None]})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(sum(cmd == 25215 for cmd, _ in bot.calls), 2)

    def test_elite_level_and_free_order_are_independently_rechecked(self):
        result, bot = self.run_chain("elite", {
            24900: [{"lev_reward": [{"lev": 1, "flag": 1}]},
                    {"lev_reward": [{"lev": 1, "flag": 2}]}],
            24915: [{"code": 1}], 24952: [order(), order(1)],
            24953: [{"flag": 1}],
        })
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 2)
        self.assertEqual([cmd for cmd, _ in bot.calls],
                         [24900, 24915, 24900, 24952, 24953, 24952])
        self.assertEqual(bot.calls[4][1], {"id": 1})

    def test_elite_level_partial_count_survives_order_query_failure(self):
        result, _ = self.run_chain("elite", {
            24900: [{"lev_reward": [{"lev": 1, "flag": 1}]},
                    {"lev_reward": [{"lev": 1, "flag": 2}]}],
            24915: [{"code": 1}], 24952: [None],
        })
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)

    def test_planes_only_claims_free_track(self):
        result, bot = self.run_chain("planes", {
            28616: [order(), order(1)], 28617: [{"flag": 1}]})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(bot.calls[1], (28617, {"id": 1}))

    def test_planes_paid_track_ready_does_not_trigger_purchase_or_claim(self):
        result, bot = self.run_chain("planes", {28616: [order(1)]})
        self.assertTrue(result.ok)
        self.assertEqual(bot.calls, [(28616, {})])

    def test_planes_unlocked_sparse_missing_level_is_claimable(self):
        initial = {"lev": 1, "period": 2, "list": []}
        result, _ = self.run_chain("planes", {
            28616: [initial, order(1)], 28617: [{"flag": 1}]})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)

    def test_planes_locked_level_never_claims(self):
        result, bot = self.run_chain("planes", {28616: [order(level=0)]})
        self.assertTrue(result.ok)
        self.assertEqual(bot.calls, [(28616, {})])

    def test_planes_unchanged_or_changed_period_is_not_confirmed(self):
        for after in (order(), order(1, period=3)):
            with self.subTest(after=after):
                result, bot = self.run_chain("planes", {
                    28616: [order(), after], 28617: [{"flag": 1}]})
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(len(bot.calls), 3)

    def test_planes_status_two_is_invalid_not_claimed(self):
        result, bot = self.run_chain("planes", {28616: [order(2)]})
        self.assertFalse(result.ok)
        self.assertEqual(bot.calls, [(28616, {})])

    def test_elfin_requires_awards_and_idle_slot_after_claim(self):
        result, bot = self.run_chain("elfin", {
            26500: [{"sprite_hatchs": [{"id": 1, "state": 2}]},
                    {"sprite_hatchs": [{"id": 1, "state": 0}]}],
            26506: [{"result": 1, "id": 1,
                     "awards": [{"item_bid": 10, "item_num": 1}]}]})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual([cmd for cmd, _ in bot.calls], [26500, 26506, 26500])

    def test_elfin_missing_awards_does_not_count(self):
        result, bot = self.run_chain("elfin", {
            26500: [{"sprite_hatchs": [{"id": 1, "state": 2}]}],
            26506: [{"result": 1, "id": 1, "awards": []}]})
        self.assertFalse(result.ok)
        self.assertEqual(len(bot.calls), 2)

    def test_endless_first_reward_has_matching_type_and_claimed_id(self):
        with patch.object(MN, "ENDLESS_TYPES", (5,)):
            result, bot = self.run_chain("endless", {
                23903: [{"type": 5, "id": 1, "status": 1,
                         "max_id": 10000, "rewarded": []},
                        {"type": 5, "id": 2, "status": 0,
                         "max_id": 10000, "rewarded": [{"id": 1}]}],
                23904: [{"code": 1, "type": 5}]})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertNotIn(23901, [cmd for cmd, _ in bot.calls])

    def test_endless_wrong_type_stops_before_claim(self):
        result, bot = self.run_chain("endless", {
            23903: [{"type": 1, "id": 1, "status": 1,
                     "max_id": 10000, "rewarded": []}]})
        self.assertFalse(result.ok)
        self.assertEqual(len(bot.calls), 1)

    def test_friend_give_and_draw_recheck_binary_flags(self):
        gave, drew = friend(1, 1), friend(1, 0)
        result, bot = self.run_chain("friend", {
            13300: [friend(), gave, gave, drew],
            13317: [{"code": 1, "type": 0, "list": gave["friend_list"]},
                    {"code": 1, "type": 1, "list": drew["friend_list"]}]})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 2)
        self.assertEqual([cmd for cmd, _ in bot.calls],
                         [13300, 13317, 13300, 13300, 13317, 13300])

    def test_friend_respects_remaining_quota(self):
        initial = friend()
        initial["friend_list"].append({
            "rid": 3, "srv_id": "friend", "is_present": 0, "is_draw": 0})
        after = copy.deepcopy(initial)
        after["friend_list"][0]["is_present"] = 1
        audit = MN._Claims(FakeBot({
            13300: [initial, after],
            13317: [{"code": 1, "type": 0, "list": after["friend_list"]}]}))
        self.assertEqual(MN.friend_stamina(audit.bot, do_draw=False, _audit=audit), 1)
        self.assertEqual(len(audit.bot.calls[1][1]["list"]), 1)

    def test_friend_wrong_server_ack_is_not_success(self):
        wrong = friend(1)
        wrong["friend_list"][0]["srv_id"] = "other"
        result, bot = self.run_chain("friend", {
            13300: [friend()],
            13317: [{"code": 1, "type": 0, "list": wrong["friend_list"]}]})
        self.assertFalse(result.ok)
        self.assertEqual(len(bot.calls), 2)

    def test_friend_unchanged_flags_are_not_confirmed(self):
        result, bot = self.run_chain("friend", {
            13300: [friend(), friend()],
            13317: [{"code": 1, "type": 0, "list": friend(1)["friend_list"]}]})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(bot.calls), 3)

    def test_guildbox_recheck_requires_selected_box_owned_by_exact_role(self):
        for after, expected in ((box(7, "test"), True),
                                (box(7, "other"), False),
                                (box(8, "test"), False),
                                (box(7, "test", order=2), False)):
            with self.subTest(after=after):
                result, bot = self.run_chain("guildwar", {
                    24220: [box(), after], 24221: [{"result": 1}]})
                self.assertEqual(result.ok, expected)
                self.assertEqual(result.done, int(expected))
                self.assertEqual([cmd for cmd, _ in bot.calls], [24220, 24221, 24220])

    def test_guildbox_malformed_occupant_prevents_claim(self):
        initial = box()
        initial["guild_war_box"].append({"order": 2, "rid": 7})
        result, bot = self.run_chain("guildwar", {24220: [initial]})
        self.assertFalse(result.ok)
        self.assertEqual(len(bot.calls), 1)

    def test_guildbox_expired_or_already_claimed_never_opens(self):
        expired = box()
        expired["end_time"] = 100
        for initial in (expired, box(7, "test")):
            with self.subTest(initial=initial):
                result, bot = self.run_chain("guildwar", {24220: [initial]})
                self.assertTrue(result.ok)
                self.assertTrue(result.idle)
                self.assertEqual(len(bot.calls), 1)

    def test_dry_preview_counts_plan_and_sends_no_mutation(self):
        result, bot = self.run_chain("heaven_award", {25200: [heaven()]}, dry=True)
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual(result.replies[0]["planned"], 1)
        self.assertEqual(bot.calls, [(25200, {})])

    def test_cancel_before_start_sends_nothing_and_keeps_seven_failures(self):
        bot = FakeBot({})
        result = MN.run_all_result(bot, stop=lambda: True)
        self.assertFalse(result.ok)
        self.assertEqual(len(result.replies), 7)
        self.assertEqual(bot.calls, [])

    def test_cancel_after_claim_prevents_recheck_and_next_claim(self):
        bot = FakeBot({25200: [heaven()], 25215: [{"code": 1, "id": 1}]})
        result = MN.run_all_result(
            bot, skip=("elite", "planes", "guildwar", "elfin", "endless", "friend"),
            stop=lambda: any(cmd == 25215 for cmd, _ in bot.calls))
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(bot.calls), 2)

    def test_legacy_success_map_and_failed_structured_result(self):
        bot = FakeBot({25200: [{"chapter_info": []}]})
        skip = ("elite", "planes", "guildwar", "elfin", "endless", "friend")
        self.assertEqual(MN.run_all(bot, skip), {"heaven_award": 0})
        with self.assertRaises(RuntimeError) as failure:
            MN.run_all(FakeBot({25200: [None]}), skip)
        self.assertFalse(failure.exception.result.ok)
        self.assertEqual(failure.exception.result.replies[0]["key"], "heaven_award")

    def test_gui_wrapper_preserves_failure_and_passes_stop_and_dry(self):
        expected, _ = self.run_chain("heaven_award", {25200: [None]})
        bot, stop = object(), lambda: False
        with patch.object(MN, "run_all_result", return_value=expected) as run:
            result = TR._mk_new_chains().run(
                bot, {"stop": stop, "params": {"chains": {"dry_run": True}}})
        self.assertIs(result, expected)
        self.assertIs(run.call_args.kwargs["stop"], stop)
        self.assertTrue(run.call_args.kwargs["dry"])

    def test_duplicate_ids_and_boolean_states_are_invalid(self):
        for initial in ({"chapter_info": [{"id": 1}, {"id": 1}]}, heaven(True)):
            with self.subTest(initial=initial):
                result, bot = self.run_chain("heaven_award", {25200: [initial]})
                self.assertFalse(result.ok)
                self.assertEqual(len(bot.calls), 1)


if __name__ == "__main__":
    unittest.main()
