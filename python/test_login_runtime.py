"""Isolated login timing, typed replies, and role-bound cache regressions."""

import json
from pathlib import Path
import socket
import struct
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import nvshen_bot as NB
import offline_login3 as OL
import task_runner as TR


class Clock:
    value = 100.0

    def now(self):
        return self.value


class Client:
    def __init__(self, clock, batches=(), frames=()):
        self.clock = clock
        self.batches = list(batches)
        self.frames = list(frames)
        self.calls = []
        self.options = []
        self.sock = object()

    def send(self, command, values):
        self.calls.append((command, values))

    def pump(self, **options):
        self.options.append(options)
        batch = self.batches.pop(0) if self.batches else []
        self.clock.value += 0.01 if batch else options["seconds"]
        self.frames.extend(batch)
        return batch

    def close(self):
        self.sock = None
        self._role_session_lease = None
        self._account_session_lease = None

    def now(self):
        return 1793376000


class LoginRuntimeTests(unittest.TestCase):
    def setUp(self):
        import tempfile
        import session_lease
        self.lease_folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.lease_folder.cleanup)
        lease_patch = patch.object(session_lease, "default_root", return_value=Path(self.lease_folder.name))
        lease_patch.start()
        self.addCleanup(lease_patch.stop)
        self.clock = Clock()
        self.login = OL.OfflineLogin.__new__(OL.OfflineLogin)
        self.login.assets = {"lev": 1, "coin": 999, "activity": 99}
        self.login.last_error = "old diagnostic"
        self.login.account, self.login.ch = "fixture-account", SimpleNamespace(id="gjx")
        self.addCleanup(lambda: (getattr(self.login, "_asset_cli", None) or SimpleNamespace(close=lambda: None)).close())
        self.logs = []
        self.login.log = self.logs.append
        self.fresh = {"lev": 100, "coin": 12, "activity": 0}
        self.clock_patch = patch.object(OL.time, "monotonic", self.clock.now)
        self.clock_patch.start()
        self.addCleanup(self.clock_patch.stop)

    def enter(self, batches=(), frames=()):
        client = Client(self.clock, batches, frames)
        result = self.login.enter(client, 42, "synthetic-server")
        return client, result

    def test_valid_entry_does_not_wait_twelve_seconds(self):
        client, ok = self.enter([
            [(10102, {"code": 1})], [(10302, self.fresh)]])
        self.assertTrue(ok)
        self.assertLess(self.clock.value - 100, 1)
        self.assertEqual([command for command, _ in client.calls], [10102, 10300])
        self.assertTrue(client.options[0]["until"](10102))
        self.assertFalse(client.options[0]["until"](12741))
        self.assertTrue(client.options[1]["until"](10302))
        self.assertEqual(self.login.assets, self.fresh)
        self.assertEqual(self.login.last_error, "")

    def test_coalesced_assets_after_ack_are_preserved_and_init_is_still_sent(self):
        client, ok = self.enter([[
            (10102, {"code": 1}), (10301, {"name": "synthetic"}),
            (10302, self.fresh)]])
        self.assertTrue(ok)
        self.assertEqual(len(client.options), 1)
        self.assertEqual([command for command, _ in client.calls], [10102, 10300])
        self.assertEqual(self.login.assets, self.fresh)

    def test_pre_ack_assets_and_prior_role_cache_cannot_satisfy_entry(self):
        client, ok = self.enter([
            [(10302, self.fresh), (10102, {"code": 1})]],
            frames=[(10302, self.fresh)])
        self.assertFalse(ok)
        self.assertEqual(self.login.assets, {})
        self.assertIn("10302", self.login.last_error)
        self.assertLessEqual(self.clock.value - 100, 8.1)
        self.assertEqual(self.login._asset_frame_start, len(client.frames))

    def test_explicit_rejection_does_not_send_initialization_or_wait(self):
        client, ok = self.enter([[(10102, {"code": 0, "msg": "rejected"})]])
        self.assertFalse(ok)
        self.assertEqual(self.login.last_error, "rejected")
        self.assertEqual([command for command, _ in client.calls], [10102])
        self.assertLess(self.clock.value - 100, 1)
        self.assertEqual(self.login.assets, {})

    def test_corrupt_ack_is_not_accepted_even_if_code_was_decoded(self):
        client, ok = self.enter([[
            (10102, {"code": 1, "_dec_err": "truncated"})]])
        self.assertFalse(ok)
        self.assertEqual([command for command, _ in client.calls], [10102])

    def test_incomplete_ack_is_not_accepted(self):
        client, ok = self.enter([[(10102, {"msg": "not a verdict"})]])
        self.assertFalse(ok)
        self.assertEqual([command for command, _ in client.calls], [10102])

    def test_notice_is_not_an_entry_ack_and_total_deadline_is_bounded(self):
        client, ok = self.enter([[(12741, {"code": 1, "msg": "notice"})]])
        self.assertFalse(ok)
        self.assertEqual([command for command, _ in client.calls], [10102])
        self.assertGreaterEqual(self.clock.value - 100, 12)
        self.assertLessEqual(self.clock.value - 100, 12.1)
        self.assertIn("10102", self.login.last_error)

    def test_closed_socket_stops_waiting(self):
        client = Client(self.clock)
        client.sock = None
        self.assertFalse(self.login.enter(client, 42, "synthetic-server"))
        self.assertIn("断开", self.login.last_error)
        self.assertEqual(len(client.options), 1)

    def test_corrupt_asset_push_is_ignored_until_a_valid_push(self):
        _, ok = self.enter([
            [(10102, {"code": 1})],
            [(10302, dict(self.fresh, _dec_err="truncated"))],
            [(10302, self.fresh)]])
        self.assertTrue(ok)
        self.assertEqual(self.login.assets, self.fresh)

    def test_nonempty_but_incomplete_assets_do_not_allow_task_start(self):
        _, ok = self.enter([
            [(10102, {"code": 1})], [(10302, {"coin": 1})]])
        self.assertFalse(ok)
        self.assertEqual(self.login.assets, {})

    def test_entry_send_failure_does_not_leave_prior_assets(self):
        client = Client(self.clock)
        client.send = Mock(side_effect=OSError("synthetic disconnect"))
        self.assertFalse(self.login.enter(client, 42, "synthetic-server"))
        self.assertEqual(self.login.assets, {})
        self.assertIn("OSError", self.login.last_error)

    def test_get_assets_for_new_client_does_not_reuse_another_client_cache(self):
        client = Client(self.clock, [[(10302, self.fresh)]],
                        [(10302, {"lev": 1, "coin": 999, "activity": 99})])
        self.login._asset_cli = object()
        self.assertEqual(self.login.get_assets(client), self.fresh)
        self.assertEqual([command for command, _ in client.calls], [10300])

    def test_get_assets_decodes_latest_raw_frame_within_current_entry(self):
        schema = json.loads(Path("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        body = codec.enc_fields(schema["recv"]["10302"], self.fresh)
        client = Client(self.clock, frames=[(10302, self.fresh), (10302, body)])
        client.codec = codec
        self.login._asset_cli = client
        self.login._asset_frame_start = 1
        assets = self.login.get_assets(client)
        self.assertEqual(assets["coin"], 12)
        self.assertEqual(assets["activity"], 0)
        self.assertEqual(client.calls, [])

    def test_failed_entry_cannot_be_rescued_by_pre_ack_frame_cache(self):
        client, ok = self.enter([[
            (10302, self.fresh), (10102, {"code": 0, "msg": "denied"})]])
        self.assertFalse(ok)
        self.assertEqual(self.login.get_assets(client, wait=0), {})

    def test_real_codec_and_socket_process_fragmented_ack_and_fresh_assets(self):
        self.clock_patch.stop()
        schema = json.loads(Path("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        remote.settimeout(2)
        client = NB.GameClient(codec, "loopback-only", 0)
        client.sock = local
        errors, seen = [], []

        def receive(count):
            data = bytearray()
            while len(data) < count:
                chunk = remote.recv(count - len(data))
                if not chunk:
                    raise EOFError("fixture closed")
                data.extend(chunk)
            return bytes(data)

        def read_packet(expected):
            size, = struct.unpack(">I", receive(4))
            command, = struct.unpack(">H", receive(size)[:2])
            seen.append(command)
            if command != expected:
                raise RuntimeError(f"expected {expected}, received {command}")

        def packet(command, values):
            body = codec.enc_fields(schema["recv"][str(command)], values)
            return struct.pack(">IH", len(body) + 2, command) + body

        def serve():
            try:
                read_packet(1197)
                read_packet(10102)
                reply = packet(10102, {"code": 1, "msg": "", "timestamp": 100,
                                       "world_lev": 1})
                remote.sendall(reply[:5])
                time.sleep(0.01)
                remote.sendall(reply[5:])
                read_packet(10300)
                remote.sendall(packet(10302, self.fresh))
            except Exception as error:
                errors.append(repr(error))

        worker = threading.Thread(target=serve, daemon=True)
        worker.start()
        try:
            started = time.monotonic()
            self.assertTrue(self.login.enter(client, 42, "synthetic-server"),
                            self.login.last_error)
            self.assertLess(time.monotonic() - started, 2)
            self.assertEqual(self.login.assets["coin"], 12)
            self.assertEqual(seen, [1197, 10102, 10300])
        finally:
            client.close()
            remote.close()
            worker.join(3)
        self.assertFalse(worker.is_alive())
        self.assertEqual(errors, [])

    def test_failed_sdk_refresh_discards_pending_gateway_and_old_assets(self):
        previous = Client(self.clock)
        self.login._pending_cli = previous
        self.login.sdk_login = lambda: (False, "synthetic SDK refusal")
        self.assertEqual(self.login.fetch_roles("synthetic-server"), [])
        self.assertIsNone(self.login._pending_cli)
        self.assertIsNone(previous.sock)
        self.assertEqual(self.login.assets, {})
        self.assertEqual(self.login.last_error, "synthetic SDK refusal")

    def test_wrapper_recovery_never_enters_another_role_or_server(self):
        previous = Client(self.clock)
        self.login._pending_cli = previous
        self.login.enter = lambda *args: True
        self.login._codec = lambda: None
        self.login.uid, self.login.code, self.login.cfg = "fixture", "fixture", {}
        self.login.account, self.login.ch = "fixture-account", SimpleNamespace(id="gjx")
        role = {"rid": 42, "srv_id": "synthetic-server"}
        bot = self.login.connect(role)
        self.login.fetch_roles = Mock(return_value=[
            {"rid": 42, "srv_id": "another-server"}])
        self.login.connect = Mock()
        self.assertFalse(bot.ensure_conn(force=True))
        self.login.connect.assert_not_called()
        self.assertEqual(bot.role, role)

    def test_runner_recovery_refuses_same_rid_on_another_server(self):
        role = {"rid": 42, "srv_id": "synthetic-server"}
        login = SimpleNamespace(
            fetch_roles=Mock(return_value=[
                {"rid": 42, "srv_id": "another-server"}]),
            connect=Mock())
        bot = SimpleNamespace(cli=Client(self.clock), role=role, ol=login)
        runner = TR.Runner(bot, params={}, log=lambda text: None)
        with patch.object(TR.time, "sleep"):
            self.assertFalse(runner._do_reconnect("synthetic"))
        login.connect.assert_not_called()
        self.assertEqual(bot.role, role)

    def test_runner_does_not_reenter_a_stale_gateway_after_failed_logins(self):
        login = SimpleNamespace(fetch_roles=Mock(return_value=[]), connect=Mock())
        bot = SimpleNamespace(cli=Client(self.clock), ol=login,
                              role={"rid": 42, "srv_id": "synthetic-server"})
        runner = TR.Runner(bot, params={}, log=lambda text: None)
        with patch.object(TR.time, "sleep"):
            self.assertFalse(runner._do_reconnect("synthetic"))
        self.assertEqual(login.fetch_roles.call_count, 5)
        login.connect.assert_not_called()


class GatewayReplyTests(unittest.TestCase):
    def setUp(self):
        import channels
        self.codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        self.login = OL.OfflineLogin.__new__(OL.OfflineLogin)
        self.login.uid, self.login.code, self.login.salt = "fixture-uid", "fixture-code", "fixture-salt"
        self.login.account = "fixture-account"
        self.login._account_session_lease = Mock(return_value=object())
        self.login.cfg = {"device_id": "fixture-device", "idfa": "fixture-fingerprint"}
        self.login.ch = channels.get_channel("gjx")
        self.login._gw = Mock(return_value=("fixture-host", 12345))
        self.login._codec = lambda: self.codec
        self.login.log = Mock()
        self.login.gateway_attempts = []
        self.login.last_error = ""
        self.value = {
            "code": 1, "msg": "", "least_career": 0, "roles": [{
                "rid": 42, "srv_id": "fixture-server", "name": "fixture-role",
                "lev": 100, "sex": 0, "career": 0, "face_id": 0, "is_online": 0}]}

    def run_gateway(self, value=None, *, body=None, send_error=None, no_reply=False):
        if body is None:
            body = self.codec.enc_fields(self.codec.recv["1110"], value or self.value)
        client = SimpleNamespace(connect=Mock(), send_prev=Mock(), pump=Mock(),
                                 _send_raw=Mock(side_effect=send_error), close=Mock(),
                                 frames=[] if no_reply else [(1110, body)])
        with patch.object(OL, "GameClient", return_value=client):
            result = self.login.gateway_login("fixture-server")
        return result, client, self.login.gateway_attempts[-1]

    def test_complete_current_reply_returns_roles_without_serializing_private_fields(self):
        (client, roles), original, trace = self.run_gateway()
        self.assertIs(client, original)
        self.assertEqual(roles, self.value["roles"])
        self.assertEqual(trace, {
            "server": "fixture-server", "replyReceived": True, "code": 1,
            "roleCount": 1, "outcome": "roles-returned"})
        original.close.assert_not_called()
        self.assertEqual(self.login.last_error, "")
        for private in ("fixture-uid", "fixture-code", "fixture-salt", "fixture-role"):
            self.assertNotIn(private, json.dumps(trace))

    def test_rejection_with_role_rows_never_authenticates(self):
        value = dict(self.value, code=2, msg="fixture-code")
        (client, roles), original, trace = self.run_gateway(value)
        self.assertIs(client, original)
        self.assertEqual(roles, [])
        self.assertEqual(trace["outcome"], "rejected")
        self.assertEqual(trace["code"], 2)
        self.assertNotIn("fixture-code", self.login.last_error)

    def test_valid_empty_list_is_distinct_from_missing_reply(self):
        (_, roles), _, trace = self.run_gateway(dict(self.value, roles=[]))
        self.assertEqual(roles, [])
        self.assertEqual(trace["outcome"], "empty-roles")
        (client, roles), original, trace = self.run_gateway(no_reply=True)
        self.assertIsNone(client)
        self.assertEqual(roles, [])
        self.assertEqual(trace["outcome"], "no-reply")
        self.assertFalse(trace["replyReceived"])
        self.assertIn("1110", self.login.last_error)
        original.close.assert_called_once()

    def test_truncated_or_extra_payload_cannot_supply_partial_roles(self):
        body = self.codec.enc_fields(self.codec.recv["1110"], self.value)
        for malformed in (body[:-1], body + b"\0", body[:2]):
            with self.subTest(body=malformed):
                (client, roles), original, trace = self.run_gateway(body=malformed)
                self.assertIsNone(client)
                self.assertEqual(roles, [])
                self.assertEqual(trace["outcome"], "invalid-reply")
                original.close.assert_called_once()

    def test_send_exception_type_survives_without_exception_text_or_credentials(self):
        (client, roles), original, trace = self.run_gateway(
            send_error=AttributeError("fixture-code fixture-uid"))
        self.assertIsNone(client)
        self.assertEqual(roles, [])
        self.assertEqual(trace["outcome"], "exception")
        self.assertEqual(trace["exceptionType"], "AttributeError")
        self.assertIn("AttributeError", self.login.last_error)
        for private in ("fixture-code", "fixture-uid"):
            self.assertNotIn(private, self.login.last_error)
            self.assertNotIn(private, str(self.login.log.call_args_list))
        original.close.assert_called_once()

    def test_gateway_resolution_failure_is_captured_before_client_construction(self):
        self.login._gw.side_effect = KeyError("fixture-code")
        with patch.object(OL, "GameClient") as factory:
            self.assertEqual(self.login.gateway_login("fixture-server"), (None, []))
        factory.assert_not_called()
        self.assertEqual(self.login.gateway_attempts[-1]["exceptionType"], "KeyError")

    def test_missing_credentials_do_not_open_a_gateway(self):
        self.login.code = None
        with patch.object(OL, "GameClient") as factory:
            self.assertEqual(self.login.gateway_login("fixture-server"), (None, []))
        factory.assert_not_called()
        self.assertEqual(self.login.gateway_attempts[-1]["outcome"], "missing-credentials")


if __name__ == "__main__":
    unittest.main()
