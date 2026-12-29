"""Native-codec wire guards for the live ordinary Main arena catch-up."""

import json
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest

import nvshen_bot as NB
from test_bag_snapshot_runtime import page

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
from arena_catchup_guard import ArenaGuard


class ArenaWireGuardTests(unittest.TestCase):
    def setUp(self):
        self.codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        self.client = SimpleNamespace(sock=object(), rx=b"", frames=[], codec=self.codec, now=lambda: 100)
        self.guard = ArenaGuard(True)
        self.guard.arm(self.client)
        self.daily(0)
        self.frame(20030, {"is_in_combat": 0})
        self.frame(20200, {"can_combat_num": 0, "buy_combat_num": 0, "ref_time": 0})
        self.frame(20208, {"had_combat_num": 1})
        self.frame(20201, {"f_list": [{"rid": 1, "srv_id": "", "power": 1},
                                    {"rid": 2, "srv_id": "", "power": 2}]})
        self.send(10500)
        self.frame(10500, page(1, 99, 1))
        self.frame(10504, {"item_list": page(2, 10103, 3)["item_list"]})

    def frame(self, code, values):
        raw = self.codec.enc_fields(self.codec.recv[str(code)], values)
        self.client.frames.append((code, raw))

    def daily(self, value):
        self.frame(10400, {"quest_list": [{"id": 90005, "finish": 1 if value >= 3 else 0,
                                         "progress": [{"value": value, "target_val": 3}]}]})

    def send(self, code, values=None):
        self.guard.check(self.client, code, self.codec.enc_fields(self.codec.send[str(code)], values or {}))

    def challenge(self, rid=1, skip=1):
        self.send(20203, {"rid": rid, "srv_id": "", "is_auto": skip})

    def test_full_current_supplement_authorizes_one_existing_ticket_challenge(self):
        self.challenge()
        self.assertEqual(self.guard.actions, 1)
        self.assertEqual(self.guard.bags, [{"primaryTickets": 0, "mergedTickets": 3, "supplementPackets": 1}])
        with self.assertRaises(PermissionError):
            self.challenge(2)
        self.assertEqual(self.guard.actions, 1)

    def test_previous_challenge_needs_confirmed_daily_progress_before_next(self):
        self.challenge()
        with self.assertRaises(PermissionError):
            self.challenge(2)
        self.daily(1)
        self.challenge(2)
        self.assertEqual(self.guard.actions, 2)

    def test_purchase_unrelated_reward_exit_and_team_save_are_never_allowed(self):
        for command in (20207, 20301, 10406, 23804, 21317, 20008, 20062, 11212):
            with self.subTest(command=command), self.assertRaises(PermissionError):
                self.send(command)

    def test_stale_bag_missing_ticket_and_other_bag_cannot_authorize_challenge(self):
        for kind in ("stale", "empty", "other"):
            self.setUp()
            if kind == "stale":
                self.send(10500)
            else:
                self.client.frames.pop()
                if kind == "other":
                    self.frame(10505, {"item_list": page(2, 10103, 5)["item_list"]})
            with self.subTest(kind=kind), self.assertRaises(PermissionError):
                self.challenge()

    def test_preview_changed_socket_busy_completed_and_wrong_skip_are_refused(self):
        for kind in ("preview", "socket", "busy", "complete", "skip", "target", "partial"):
            self.setUp()
            if kind == "preview":
                self.guard.execute = False
            elif kind == "socket":
                self.client.sock = object()
            elif kind == "busy":
                self.frame(20030, {"is_in_combat": 1})
            elif kind == "complete":
                self.daily(3)
            elif kind == "partial":
                self.client.rx = b"partial"
            with self.subTest(kind=kind), self.assertRaises(PermissionError):
                self.challenge(99 if kind == "target" else 1, 0 if kind == "skip" else 1)

    def test_acknowledgements_require_matching_current_arena_frames_once(self):
        self.challenge()
        self.frame(20004, {"combat_type": 11})
        with self.assertRaises(PermissionError):
            self.send(20005)
        self.frame(20004, {"combat_type": 2})
        self.send(20005)
        with self.assertRaises(PermissionError):
            self.send(20005)

    def test_refresh_requires_prior_confirmed_progress_and_is_bounded(self):
        self.challenge()
        with self.assertRaises(PermissionError):
            self.send(20206)
        self.daily(1)
        self.send(20206)
        self.challenge()
        self.assertEqual(self.guard.actions, 2)
        with self.assertRaises(PermissionError):
            self.send(20206)

    def test_reads_are_empty_and_cannot_reset_other_account_guard(self):
        with self.assertRaises(PermissionError):
            self.guard.check(self.client, 10500, b"unexpected")
        with self.assertRaises(PermissionError):
            self.guard.arm(self.client)


if __name__ == "__main__":
    unittest.main()
