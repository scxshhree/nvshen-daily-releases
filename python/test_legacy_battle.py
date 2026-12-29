"""Legacy story entry: synthetic playback, no real login or consumables."""

import unittest
from unittest.mock import patch
from types import SimpleNamespace

import daily_runtime as DR
from battle_modes import Bot
import nvshen_bot as NB
from test_legacy_daily import load_audit


class Client:
    def __init__(self, batches=(), old=()):
        self.frames = list(old)
        self.batches = iter(batches)
        self.commands = []
        self.sock = object()

    def send(self, cmd, values, **options):
        self.commands.append((cmd, values))

    def pump(self, **options):
        rows = next(self.batches, [])
        self.frames.extend(rows)
        if not rows:
            self.sock = None
        return rows


def battle(cmd, combat_type=3, **values):
    return cmd, dict(combat_type=combat_type, **values)


class LegacyBattleTests(unittest.TestCase):
    def test_story_audit_requires_explicit_isolated_execution_before_account_lookup(self):
        audit = load_audit()
        for execute, tasks, finalize, preview in ((False, "", False, False),
                                                (True, "arena", False, False),
                                                (True, "", True, False),
                                                (True, "", False, True)):
            args = SimpleNamespace(story_battle=True, execute=execute, tasks=tasks,
                                   finalize=finalize, preview_rewards=preview, inspect="")
            with self.subTest(args=args), patch.object(audit, "saved_account") as saved:
                with self.assertRaisesRegex(RuntimeError, "单次剧情战斗"):
                    audit.run(args)
                saved.assert_not_called()

    def test_legacy_playback_uses_shared_ack_mapping(self):
        frames = [battle(cmd) for cmd in (20000, 20027, 20002, 20004, 20020, 20013)]
        frames.append(battle(20006, result=1))
        client = Client(old=frames)
        result = NB.play_battle(client, None, lambda _: None, after=0, combat_type=3)
        self.assertEqual(result["result"], 1)
        self.assertEqual([cmd for cmd, _ in client.commands],
                         [DR.BATTLE_ACKS[cmd] for cmd in (20027, 20002, 20004, 20020, 20013)])

    def test_default_wait_does_not_reuse_old_settlement(self):
        client = Client(old=[battle(20006, result=1)])
        client.sock = None
        self.assertIsNone(NB.play_battle(client, None, lambda _: None, combat_type=3))
        self.assertEqual(client.commands, [])

    def test_unrelated_battle_is_not_acknowledged_or_settled(self):
        client = Client(old=[battle(20027, 11), battle(20006, 11, result=1)])
        client.sock = None
        self.assertIsNone(NB.play_battle(client, None, lambda _: None, after=0, combat_type=3))
        self.assertEqual(client.commands, [])

    def test_world_boss_skips_once_after_matching_setup_and_can_fall_back(self):
        for accepted in (0, 1):
            result = {"all_dps": 123}
            client = Client(old=[battle(20027, 41), (20001, {"code": 1}),
                                 battle(20002, 25), battle(20002, 41),
                                 (20062, {"code": accepted, "msg": ""}), (28802, result)])
            bot = Bot.__new__(Bot)
            bot.cli, bot.log, bot.settle = client, lambda _: None, []
            self.assertEqual(bot.fight({28802}, after=0, combat_type=41, skip_world_boss=True), result)
            self.assertEqual([code for code, _ in client.commands],
                             [20001, 20062] + ([] if accepted else [20019]))

    def test_world_boss_skip_without_its_native_playback_is_rejected(self):
        bot = Bot.__new__(Bot)
        bot.cli, bot.log = Client(), lambda _: None
        with self.assertRaisesRegex(ValueError, "holiday-boss playback"):
            bot.fight({20006}, after=0, combat_type=25, skip_world_boss=True)
        self.assertEqual(bot.cli.commands, [])

    def test_debug_notice_uses_current_battle_type_not_an_empty_field(self):
        client = Client(old=[battle(20027), (10957, {}), battle(20006, result=1)])
        self.assertIsNotNone(NB.play_battle(client, None, lambda _: None,
                                          after=0, combat_type=3))
        self.assertIn((10958, {"combat_msg": "[fight_type:3]"}), client.commands)

    def test_story_wait_includes_frames_coalesced_with_typed_reply(self):
        client = Client([[(20030, {"is_in_combat": 0})],
                         [(13003, {"code": 1}), battle(20027), battle(20002),
                          battle(20004), battle(20006, result=1)]])
        result = NB.run_story_battle(client, None, lambda _: None)
        self.assertIsNotNone(result)
        self.assertEqual(result["result"], 1)
        self.assertEqual([cmd for cmd, _ in client.commands],
                         [20030, 13003, 20001, 20019, 20005])
        self.assertEqual(client.commands[1][1], {"is_auto": 0})

    def test_non_idle_or_unknown_preflight_never_challenges(self):
        for data in (None, {}, {"is_in_combat": 1}, {"is_in_combat": False},
                     {"is_in_combat": 0, "_dec_err": "bad"},
                     {"is_in_combat": 0, "_trailing": 1}):
            client = Client([[] if data is None else [(20030, data)]])
            with self.subTest(data=data):
                self.assertIsNone(NB.run_story_battle(client, None, lambda _: None))
                self.assertEqual(client.commands, [(20030, {})])

    def test_unknown_or_rejected_challenge_never_uses_quick_combat_or_exit(self):
        for rows in ([], [(13003, {"code": 0})], [(13003, {"_dec_err": "bad"})]):
            client = Client([[(20030, {"is_in_combat": 0})], rows])
            with self.subTest(rows=rows):
                self.assertIsNone(NB.run_story_battle(client, None, lambda _: None))
                self.assertEqual([cmd for cmd, _ in client.commands], [20030, 13003])

    def test_stop_before_preflight_never_queries_or_exits(self):
        client = Client()
        self.assertIsNone(NB.run_story_battle(client, None, lambda _: None, stop=lambda: True))
        self.assertEqual(client.commands, [])

    def test_stop_after_preflight_never_challenges(self):
        client = Client([[(20030, {"is_in_combat": 0})]])
        stopped = iter([False, True])
        self.assertIsNone(NB.run_story_battle(client, None, lambda _: None,
                                            stop=lambda: next(stopped)))
        self.assertEqual(client.commands, [(20030, {})])

    def test_partial_challenge_send_is_not_replayed(self):
        client = Client([[(20030, {"is_in_combat": 0})]])
        original = client.send

        def send(cmd, values, **options):
            original(cmd, values, **options)
            if cmd == 13003:
                raise OSError("partial send")

        with patch.object(client, "send", side_effect=send):
            self.assertIsNone(NB.run_story_battle(client, None, lambda _: None))
        self.assertEqual([cmd for cmd, _ in client.commands], [20030, 13003])


if __name__ == "__main__":
    unittest.main()
