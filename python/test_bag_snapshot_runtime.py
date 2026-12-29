"""Registered bag queries must verify all four pages, not partial row counts."""

import copy
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import task_feature as TF
import task_runner as TR


def page(item_id=1, base_id=100, quantity=2):
    return {"volume": 100, "open_times": 0,
            "item_list": [{"id": item_id, "base_id": base_id, "quantity": quantity}]}


class BagSnapshotTests(unittest.TestCase):
    def setUp(self):
        self.bot = SimpleNamespace(cli=SimpleNamespace(sock=object()))
        self.context = {"bag": {"stale": 1}, "log": lambda _: None}
        self.values = {cmd: page(cmd, 100 if cmd < 10502 else 200)
                       for cmd in range(10500, 10504)}
        self.calls = []
        self.waits = []
        self.after = lambda command: None
        def ask(client, command, body=None, **kwargs):
            self.assertIs(client, self.bot.cli)
            self.calls.append(command)
            self.waits.append(kwargs.get("secs"))
            self.after(command)
            value = self.values[command]
            if isinstance(value, Exception):
                raise value
            return copy.deepcopy(value)
        self.ask = patch.object(TR, "ask", side_effect=ask)
        self.ask.start()
        self.addCleanup(self.ask.stop)

    def run_bag(self):
        return TR._mk_bag().run(self.bot, self.context)

    def test_four_complete_pages_aggregate_same_bid_but_different_item_ids(self):
        result = self.run_bag()
        self.assertTrue(result.ok)
        self.assertEqual(self.calls, list(range(10500, 10504)))
        self.assertEqual(self.context["bag"], {100: 4, 200: 4})
        self.assertEqual(len(result.replies), 4)
        self.assertTrue(all(row["verified"] for row in result.replies))

    def test_each_page_has_a_bounded_twenty_second_read_without_duplicate_requests(self):
        result = self.run_bag()
        self.assertTrue(result.ok)
        self.assertEqual(self.calls, [10500, 10501, 10502, 10503])
        self.assertEqual(self.waits, [20.0] * 4)

    def test_missing_page_is_failure_and_never_publishes_partial_bag(self):
        self.values[10500] = None
        result = self.run_bag()
        self.assertFalse(result.ok)
        self.assertNotIn("bag", self.context)
        self.assertEqual(sum(row["verified"] for row in result.replies), 3)
        self.assertIn("3/4", result.detail)

    def test_malformed_page_and_items_are_not_counted_as_empty_success(self):
        bad = [dict(page(), _trailing=1), dict(page(), _dec_err="bad"),
               dict(page(), volume=True), dict(page(), open_times=256),
               dict(page(), item_list=None),
               dict(page(), item_list=[{"id": True, "base_id": 100, "quantity": 1}]),
               dict(page(), item_list=[{"id": 1, "base_id": 100, "quantity": -1}]),
               dict(page(), item_list=page()["item_list"] * 2)]
        for value in bad:
            with self.subTest(value=value):
                self.values[10501] = value
                self.context["bag"] = {"stale": 1}
                result = self.run_bag()
                self.assertFalse(result.ok)
                self.assertNotIn("bag", self.context)

    def test_valid_empty_pages_are_complete_not_missing(self):
        self.values = {cmd: {"volume": 0, "open_times": 0, "item_list": []}
                       for cmd in self.values}
        result = self.run_bag()
        self.assertTrue(result.ok)
        self.assertEqual(self.context["bag"], {})
        self.assertEqual(result.done, 0)

    def test_pre_cancel_sends_nothing_and_invalidates_stale_context(self):
        self.context["stop"] = lambda: True
        self.assertFalse(self.run_bag().ok)
        self.assertEqual(self.calls, [])
        self.assertNotIn("bag", self.context)

    def test_cancel_in_first_query_stops_later_pages(self):
        stopped = [False]
        self.context["stop"] = lambda: stopped[0]
        self.after = lambda command: stopped.__setitem__(0, True)
        self.assertFalse(self.run_bag().ok)
        self.assertEqual(self.calls, [10500])
        self.assertNotIn("bag", self.context)

    def test_connection_switch_never_reads_later_pages_or_publishes_partial(self):
        original = self.bot.cli
        self.after = lambda command: setattr(self.bot, "cli", SimpleNamespace(sock=object()))
        result = self.run_bag()
        self.assertFalse(result.ok)
        self.assertEqual(self.calls, [10500])
        self.assertNotIn("bag", self.context)
        self.assertIsNot(self.bot.cli, original)

    def test_query_transport_exception_is_failure_without_resend(self):
        self.values[10500] = OSError("fixture")
        result = self.run_bag()
        self.assertFalse(result.ok)
        self.assertEqual(self.calls.count(10500), 1)
        self.assertNotIn("bag", self.context)

    def test_bag_collects_native_supplements_instead_of_stopping_at_base_reply(self):
        self.ask.stop()
        for command in range(10500, 10504):
            with self.subTest(command=command):
                client = SimpleNamespace(send=Mock())
                def pump(**options):
                    self.assertNotIn("until", options)
                    self.assertGreaterEqual(options["quiet_break"], .2)
                    return [(10302, {"activity": 100}), (command, page())]
                client.pump = pump
                with patch.object(TF.time, "time", side_effect=[0, 0, 0, 10]):
                    self.assertEqual(TR.ask(client, command), page())


if __name__ == "__main__":
    unittest.main()
