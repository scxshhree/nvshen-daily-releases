"""Hot asset schema and shared asset validation, using only local evidence."""

import importlib.util
import json
from pathlib import Path
import socket
import struct
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import daily_fixes as DF
import nvshen_bot as NB
import offline_login3 as OL
import task_feature as TF
import task_runner as TR


ROOT = Path(__file__).resolve().parents[1]


def asset(**values):
    return dict({"lev": 262, "coin": 123, "activity": 100, "energy": 2000}, **values)


class AssetRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.schema = json.loads((ROOT / "bot/protos.json").read_text(encoding="utf-8"))
        self.codec = NB.Codec(self.schema)

    def exporter(self):
        import sys
        with patch.object(sys, "path", [str(ROOT / "tools")] + sys.path):
            spec = importlib.util.spec_from_file_location(
                "asset_export_fixture", ROOT / "tools/export_asset_protocol.py")
            module = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(module)
        return module

    def test_only_two_client_proven_fields_extend_the_old_schema(self):
        expected = self.exporter().asset_fields()
        self.assertEqual(self.schema["recv"]["10302"], expected)
        self.assertEqual(len(expected), 44)
        self.assertEqual([x["name"] for x in expected[-2:]], ["fish_coin", "sea_coin"])

    def test_historical_real_asset_frame_decodes_and_round_trips_completely(self):
        captured = json.loads((ROOT / "device/real_frames.json").read_text(encoding="utf-8"))
        bodies = [bytes.fromhex(body) for command, body in captured["s2c"] if command == 10302]
        self.assertTrue(bodies)
        for body in bodies:
            decoded = self.codec.decode(10302, body)
            self.assertNotIn("_trailing", decoded)
            self.assertNotIn("_dec_err", decoded)
            self.assertEqual(len(body), 170)
            self.assertEqual(self.codec.enc_fields(self.codec.recv["10302"], decoded), body)

    def test_truncated_and_future_extended_asset_frames_are_not_valid(self):
        body = self.codec.enc_fields(self.codec.recv["10302"], asset())
        for broken in (body[:-8], body[:-1], body + b"\x00\x00\x00\x01"):
            with self.subTest(length=len(broken)):
                self.assertFalse(OL.OfflineLogin._valid_assets(self.codec.decode(10302, broken)))

    def test_login_rejects_partial_undecoded_boolean_and_out_of_range_assets(self):
        for broken in (dict(asset(), _trailing=8), dict(asset(), _dec_err="bad"),
                       dict(asset(), _no_schema=True), asset(coin=True), asset(lev=True),
                       asset(activity=65536), asset(coin=1 << 32), asset(energy=-1)):
            with self.subTest(value=broken):
                self.assertFalse(OL.OfflineLogin._valid_assets(broken))

    def adapter(self, frames):
        client = SimpleNamespace(frames=frames, codec=self.codec, send=Mock(), pump=Mock(return_value=[]))
        bot = SimpleNamespace(cli=client, codec=self.codec, assets=asset())
        return TF.make_r(bot), bot

    def test_asset_reader_rejects_latest_invalid_frame_not_old_valid_cache(self):
        adapter, bot = self.adapter([(10302, asset()), (10302, dict(asset(), _trailing=8))])
        adapter._assets = asset()
        self.assertEqual(adapter.assets(refresh=True), {})
        bot.cli.send.assert_not_called()

    def test_asset_reader_observes_new_frames_even_with_existing_cache(self):
        adapter, bot = self.adapter([(10302, asset())])
        self.assertEqual(adapter.assets()["energy"], 2000)
        bot.cli.frames.append((10302, asset(energy=2200)))
        self.assertEqual(adapter.assets()["energy"], 2200)

    def test_asset_reader_never_reuses_previous_connection_or_role_assets(self):
        adapter, bot = self.adapter([(10302, asset(energy=9999))])
        self.assertEqual(adapter.assets()["energy"], 9999)
        bot.cli = SimpleNamespace(frames=[], codec=self.codec, send=Mock(), pump=Mock(return_value=[]))
        self.assertEqual(adapter.assets(secs=0), {})
        self.assertEqual(adapter.assets(secs=0), {})

    def test_resource_task_rejects_malformed_push_instead_of_success_with_zero_items(self):
        for broken in (dict(asset(), _trailing=8), {"_dec_err": "truncated"},
                       {"coin": 1}, asset(coin=True)):
            adapter, bot = self.adapter([(10302, broken)])
            with self.subTest(value=broken):
                result = TR._mk_resources().run(bot, {"log": lambda _: None})
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)

    def test_resource_task_accepts_dict_frames_and_displays_zero_balances(self):
        adapter, bot = self.adapter([(10302, asset(energy=0, fish_coin=0, sea_coin=0))])
        result = TR._mk_resources().run(bot, {"log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["reply"]["energy"], 0)

    def test_idle_energy_does_not_use_fields_from_an_invalid_snapshot(self):
        session = SimpleNamespace(assets=lambda **_: dict(asset(), _trailing=8))
        self.assertIsNone(DF._energy(session))

    def test_asset_names_follow_current_client_item_names_not_internal_fishing_labels(self):
        from task_registry import RESOURCE_FIELDS
        labels = dict(RESOURCE_FIELDS)
        self.assertEqual(labels["energy"], "派遣情報")
        self.assertEqual(labels["fish_coin"], "星幣")
        self.assertEqual(labels["sea_coin"], "火種結晶")
        self.assertNotIn("hallows_id", labels)

    def test_socket_fragmented_new_asset_snapshot_has_no_leftover_bytes(self):
        local, remote = socket.socketpair()
        client = NB.GameClient(self.codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        body = self.codec.enc_fields(self.codec.recv["10302"], asset(fish_coin=17, sea_coin=23))
        packet = struct.pack(">IH", len(body) + 2, 10302) + body
        remote.sendall(packet[:9])
        self.assertEqual(client.pump(seconds=0.01), [])
        remote.sendall(packet[9:])
        output = client.pump(seconds=0.2, until=lambda cmd: cmd == 10302)
        self.assertEqual(len(output), 1)
        data = output[0][1]
        self.assertNotIn("_trailing", data)
        self.assertEqual(data["fish_coin"], 17)
        self.assertEqual(data["sea_coin"], 23)

    def test_all_active_resource_views_use_the_client_energy_name(self):
        from PyQt5 import QtWidgets
        import dashboard
        import detail_views
        import game_info
        import panel_bag
        import panel_role
        self.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])
        home = dashboard.Dashboard(SimpleNamespace())
        self.addCleanup(home.deleteLater)
        labels = [label.text() for label in home.cards["energy"].findChildren(QtWidgets.QLabel)]
        self.assertIn("派遣情報", labels)
        self.assertEqual(next(row[1] for row in panel_bag.BagPanel.PRIMARY
                              if row[0] == "energy"), "派遣情報")
        self.assertEqual(panel_role.ASSET_CN["energy"], "派遣情報")
        self.assertEqual(panel_role.ASSET_CN["fish_coin"], "星幣")
        self.assertEqual(panel_role.ASSET_CN["sea_coin"], "火種結晶")
        self.assertEqual(game_info.EXTRA_ASSET_CN["energy_max"], "派遣情報上限")
        detail = detail_views.RoleDetail(None, res=asset())
        self.addCleanup(detail.deleteLater)
        rows = [detail.tb.item(index, 0).text() for index in range(detail.tb.rowCount())]
        self.assertIn("派遣情報", rows)


if __name__ == "__main__":
    unittest.main()
