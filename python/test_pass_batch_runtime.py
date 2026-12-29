"""Real one-window MultiWorker and junior-pass engine, with local-only accounts."""

from copy import deepcopy
from pathlib import Path
import tempfile
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from PyQt5 import QtTest
import account_dialog as AD
import offline_login3 as OL
import pass_unlock as U
import task_feature as TF
import test_main_daily_entry as MD
from test_pass_unlock import UnlockGame


class PassBatchRuntimeTests(unittest.TestCase):
    setUpClass = classmethod(MD.MainDailyTests.setUpClass.__func__)
    cleanup_window = MD.MainDailyTests.cleanup_window

    def setUp(self):
        MD.MainDailyTests.setUp(self)
        self.directory = tempfile.TemporaryDirectory()
        self.games, self.accounts, self.releases = {}, [], []
        self.callback_errors = []
        for index in range(12):
            game = UnlockGame()
            role = dict(game.bot.role, rid=70000 + index, srv_id="local-only",
                        name="LocalMain" + str(index), lev=100)
            game.bot.role = role
            account = "pass-fixture-" + str(index)
            self.games[account] = game
            self.accounts.append({
                "account": account, "password": "local-fixture-only", "enabled": True,
                "channel": "h365" if index == 11 else "gjx",
                "primary_role": {key: role[key] for key in ("rid", "srv_id", "name")}})
        def login(account, password, log, channel):
            game = self.games[account]
            return SimpleNamespace(
                fetch_roles=lambda server: [deepcopy(game.bot.role)],
                connect=lambda role: game.bot, last_error="", _pending_cli=None)
        self.extra = [
            patch.object(AD, "load_accounts", return_value=deepcopy(self.accounts)),
            patch.object(OL, "OfflineLogin", side_effect=login),
            patch.object(TF, "make_r", side_effect=lambda bot, *args, **kwargs: next(
                game.reader for game in self.games.values() if game.bot is bot)),
            patch.object(U, "RECEIPT_DIR", Path(self.directory.name) / "receipts"),
            patch("urllib.request.urlopen", side_effect=AssertionError("No live HTTP in batch fixtures")),
            patch("socket.create_connection", side_effect=AssertionError("No live socket in batch fixtures")),
        ]
        for item in self.extra:
            item.start()
        self.window.params["battlepass"] = {
            "unlock_profitable": True, "allow_meme_resources": True, "max_claim": 20}
        self.window._check_only(["battlepass"])
        self.window.sp_conc.setValue(12)
        self.results = []
        self.window.multi_batch_finished.connect(self.results.append)
        self.addCleanup(self.cleanup_batch)

    def cleanup_batch(self):
        for release in self.releases:
            release.set()
        worker = self.window.multi_worker
        if worker is not None:
            worker.stop()
            self.assertTrue(worker.wait(15000), "Local batch thread did not stop")
        self.app.processEvents()
        for item in reversed(self.extra):
            item.stop()
        self.directory.cleanup()

    def wait(self, predicate, seconds=20):
        deadline = time.monotonic() + seconds
        while not predicate() and time.monotonic() < deadline:
            self.app.processEvents()
            QtTest.QTest.qWait(2)
        self.window._flush_log()
        self.assertTrue(predicate(), "Local multi-account GUI condition timed out\n"
                        + self.window.txt_log.toPlainText()[-8000:])
        self.app.processEvents()

    def start(self):
        self.window.btn_multi.click()
        self.assertTrue(self.window._multi_active)
        self.assertFalse(self.window.btn_multi.isEnabled())

    def finish(self, count=1):
        self.wait(lambda: len(self.results) == count and not self.window._multi_active)
        self.assertFalse(self.window.multi_worker.isRunning())
        self.assertTrue(self.window.btn_multi.isEnabled())
        self.assertFalse(self.window.btn_multi_stop.isEnabled())
        self.assertEqual(len(self.results[-1]), 12)
        return self.results[-1]

    def test_twelve_native_local_pass_flows_finish_in_one_gui_with_independent_records(self):
        barrier = threading.Barrier(12)
        entered = set()
        lock = threading.Lock()
        def before(account, command):
            if command == 29332:
                with lock:
                    entered.add(account)
                barrier.wait(15)
        for account, game in self.games.items():
            game.before_action = lambda command, account=account: before(account, command)
        self.start()
        values = self.finish()
        self.assertEqual(len(entered), 12, self.window.txt_log.toPlainText())
        self.assertTrue(all(value["ok"] == 1 and value["fail"] == 0 for value in values.values()), values)
        self.assertEqual(self.window.tb_multi.rowCount(), 12)
        self.assertEqual(self.window._last_multi_results, values)
        self.assertEqual(len(list(U.RECEIPT_DIR.glob("*.json"))), 12)
        self.assertEqual(len(list((U.RECEIPT_DIR / "evidence").glob("*/*.json"))), 24)
        self.assertFalse(list(U.RECEIPT_DIR.glob("*.lock")))
        for game in self.games.values():
            codes = [command for command, _ in game.client.sent]
            self.assertEqual(codes.count(29332), 1)
            self.assertEqual(codes.count(29621), 1)
            self.assertEqual(codes.count(29333), 2)
            self.assertEqual(codes.count(29622), 2)
            saved = U.read_receipt((game.bot.role["rid"], game.bot.role["srv_id"]))
            self.assertIsNone(saved["pending"])
            self.assertEqual(set(saved["completed"]), {"29331", "29620"})
            game.bot.close.assert_called_once()
        self.start()
        again = self.finish(2)
        self.assertTrue(all(value["fail"] == 0 for value in again.values()), again)
        for game in self.games.values():
            self.assertEqual([command for command, _ in game.client.sent].count(29332), 1)

    def test_one_unknown_claim_is_reported_and_never_replayed_by_the_next_gui_batch(self):
        game = self.games[self.accounts[0]["account"]]
        def unknown(command):
            if command == 29333:
                game.ack = None
                game.claim_update = game.grant = False
        game.before_action = unknown
        self.start()
        values = self.finish()
        failed = self.accounts[0]["account"]
        self.assertEqual(values[failed]["fail"], 1)
        self.assertEqual(sum(value["fail"] for value in values.values()), 1,
                         self.window.txt_log.toPlainText())
        self.assertIn("失败", values[failed]["state"])
        self.assertEqual(U.read_receipt((game.bot.role["rid"], game.bot.role["srv_id"]))[
            "pending"]["stage"], "claim")
        game.client.sent.clear()
        game.before_action = lambda command: None
        game.ack = {"flag": 1, "msg": ""}
        self.start()
        again = self.finish(2)
        self.assertEqual(again[failed]["fail"], 1)
        self.assertEqual(game.client.sent, [])
        self.assertEqual(sum(value["fail"] for value in again.values()), 1)

    def test_closing_window_waits_for_real_workers_and_does_not_claim_after_stop(self):
        entered, release = threading.Event(), threading.Event()
        self.releases.append(release)
        game = self.games[self.accounts[0]["account"]]
        def hold(command):
            if command == 29332:
                entered.set()
                release.wait(15)
        game.before_action = hold
        self.window.show()
        self.start()
        self.wait(entered.is_set)
        worker = self.window.multi_worker
        self.assertFalse(self.window.close())
        self.assertTrue(worker.isRunning())
        self.assertTrue(self.window._closing)
        game.bot.close.assert_not_called()
        release.set()
        self.wait(lambda: not worker.isRunning() and not self.window._multi_active)
        codes = [command for command, _ in game.client.sent]
        self.assertNotIn(29333, codes)
        self.assertNotIn(29621, codes)
        game.bot.close.assert_called_once()
        self.assertIsNotNone(U.read_receipt((game.bot.role["rid"], game.bot.role["srv_id"]))["pending"])


if __name__ == "__main__":
    unittest.main()
