"""Synthetic login fixtures from current Python code, without network or user files."""
import json
from contextlib import closing
from pathlib import Path
import sys
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "python"))


def main():
    import channels
    import device_fp
    import nvshen_bot as N
    import offline_login3 as O
    import sdk_api as S

    schema = json.loads((ROOT / "python/protos.json").read_text(encoding="utf-8"))
    codec = N.Codec(schema)
    account, password = 'fixture-账号"\\', 'fixture-密码"\\'
    uid, code, token, salt, timestamp = "42", "fixture+code&=", "fixture-token", "fixture-salt", 1793620000
    plain = json.dumps({"password": password, "pf": "0", "app_ver": "3.0.0",
                        "app_id": "160031", "username": account}, ensure_ascii=False, separators=(",", ":"))
    fixture = {"syntheticOnly": True, "account": account, "password": password,
               "uid": uid, "code": code, "token": token, "salt": salt, "timestamp": timestamp,
               "fingerprint": device_fp.fp_for(account), "plain": plain, "encrypted": S.encode(plain),
               "times": [{"milliseconds": value, "t": S.make_t(value)}
                         for value in (0, 1, 1791481030333, 9999999999999)], "gateways": [], "signatures": []}
    for channel in channels.CHANNELS:
        login = O.OfflineLogin.__new__(O.OfflineLogin)
        login.ch, login.cfg = channels.get_channel(channel), device_fp.fp_for(account)
        login.uid, login.code, login.token32, login.salt = uid, code, token, salt
        login.log, login._gw, login._codec = Mock(), Mock(return_value=("192.0.2.1", 9472)), Mock(return_value=codec)
        login._account_session_lease = Mock(return_value=Mock())
        client = Mock()
        body = codec.enc_fields(codec.recv["1110"], {"code": 1, "roles": [
            {"rid": 7, "srv_id": "ns_300", "name": "Fixture", "lev": 1}]})
        client.frames = [(1110, body)]
        with patch.object(O, "GameClient", return_value=client), patch.object(O.time, "time", return_value=timestamp):
            result, roles = login.gateway_login("ns_300")
        if result is not client or len(roles) != 1:
            raise AssertionError("Synthetic Python gateway fixture failed")
        command, payload = client._send_raw.call_args.args
        assert command == 1110
        fixture["gateways"].append({"channel": channel, "serverId": "ns_300", "hex": payload.hex()})
    client = N.GameClient(codec, "192.0.2.1", 9472, log=Mock())
    client._send_raw = Mock()
    client.now = Mock(return_value=timestamp)
    for command in (1110, 10300, 16601, 16602, 16603, 20001, 10102, 1199, 65535):
        fields = client.send_prev(command)
        fixture["signatures"].append({"command": command, "fields": fields})
    path = ROOT / "rust/data/login-fixtures.json"
    path.write_text(json.dumps(fixture, ensure_ascii=False, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()

