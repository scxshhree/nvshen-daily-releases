"""Local-only positive and negative checks of protected compiled functions."""

import base64
import json
from pathlib import Path
from types import SimpleNamespace


def run():
    import app_info as AI
    import app_updater as U
    import license_guard as LG
    import stargod_access as S
    import version_policy as V
    from Crypto.PublicKey import ECC
    from Crypto.Signature import eddsa
    from paths import app_path
    checks = {}
    original = (U.PUBLIC_KEY, LG.load, S.fetch_password, V._blocked, V._reason)
    try:
        key = ECC.generate(curve="Ed25519")
        U.PUBLIC_KEY = key.public_key().export_key(format="PEM")
        def sign(value):
            value["signature"] = base64.b64encode(eddsa.new(key, "rfc8032").sign(U.canonical(value))).decode("ascii")
            return value
        manifest = sign({"schema": 1, "product": "nvshen-daily", "version": "fixture", "build": "fixture",
                         "sequence": 2, "size": 2, "sha256": "0" * 64,
                         "url": "https://example.invalid/fixture.exe", "notes": "", "published_at": 1})
        checks["validManifestAccepted"] = U.verify_manifest(manifest) == manifest
        changed = dict(manifest, size=3)
        try:
            U.verify_manifest(changed)
            checks["tamperedManifestRejected"] = False
        except ValueError:
            checks["tamperedManifestRejected"] = True
        policy = sign({"schema": 1, "product": "nvshen-daily", "revision": 1, "minimum_sequence": 2,
                       "allow_rollback": False, "release": manifest})
        checks["validPolicyAccepted"] = V.verify(policy) == policy
        checks["minimumVersionEnforced"] = V.required(policy, 1) and not V.required(policy, 2)
        try:
            V.verify(dict(policy, minimum_sequence=0))
            checks["tamperedPolicyRejected"] = False
        except ValueError:
            checks["tamperedPolicyRejected"] = True
        rollback = sign(dict(policy, allow_rollback=True))
        checks["ownerRollbackEnforced"] = V.required(rollback, 3) and not V.required(rollback, 2)
        bot = SimpleNamespace(account="FixtureSecurity", role={"name": "FixtureSecurity", "rid": 42, "srv_id": "fixture"})
        cfg = {"enabled": True, "deny": [], "allow": [], "log_hits": False}
        LG.load = lambda: cfg
        V.set_blocked(False)
        checks["normalAuthorizationAccepted"] = LG.check(bot)[0]
        cfg.update(deny=["FixtureSecurity"], deny_policy="reject")
        try:
            LG.check(bot)
            checks["deniedAuthorizationRejected"] = False
        except LG.LicenseDenied:
            checks["deniedAuthorizationRejected"] = True
        V.set_blocked(True, "fixture-version-block")
        checks["versionBlockRejectsOperations"] = LG.check(bot)[:2] == (False, "reject")
        S.fetch_password = lambda: "fixture-secret"
        checks["credentialComparisonCorrect"] = S.verify_password("fixture-secret") and not S.verify_password("fixture-wrong")
    except Exception as error:
        checks["error"] = type(error).__name__
    finally:
        U.PUBLIC_KEY, LG.load, S.fetch_password, blocked, reason = original
        V.set_blocked(blocked, reason)
    passed = bool(checks) and all(value is True for value in checks.values())
    path = Path(app_path("logs/candidate_security_check.json"))
    U.atomic_json(path, {"passed": passed, "build": AI.BUILD, "checks": checks,
                         "networkRequests": 0, "gameplayWrites": 0, "persistentSettingsChanged": False})
    return 0 if passed else 1
