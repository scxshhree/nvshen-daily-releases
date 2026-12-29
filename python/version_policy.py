"""Signed minimum-version policy, separate from the legacy update manifest."""

import base64
import json
from pathlib import Path
from urllib.parse import urljoin

import app_updater as U

FIELDS = {"schema", "product", "revision", "minimum_sequence", "allow_rollback", "release", "signature"}
_blocked = False
_reason = ""


def set_blocked(blocked, reason=""):
    global _blocked, _reason
    _blocked, _reason = bool(blocked), reason


def blocked_reason():
    return _reason if _blocked else ""


def verify(value):
    if (not isinstance(value, dict) or set(value) != FIELDS or value["schema"] != 1
            or value["product"] != "nvshen-daily"
            or type(value["revision"]) is not int or value["revision"] <= 0
            or type(value["minimum_sequence"]) is not int or value["minimum_sequence"] < 0
            or type(value["allow_rollback"]) is not bool):
        raise ValueError("版本策略无效")
    U.verify_manifest(value["release"])
    if value["minimum_sequence"] > value["release"]["sequence"]:
        raise ValueError("最低版本高于发布版本")
    from Crypto.PublicKey import ECC
    from Crypto.Signature import eddsa
    try:
        signature = base64.b64decode(value["signature"], validate=True)
        eddsa.new(ECC.import_key(U.PUBLIC_KEY), "rfc8032").verify(U.canonical(value), signature)
    except (ValueError, TypeError, KeyError) as error:
        raise ValueError("版本策略签名无效") from error
    return value


def fetch(manifest_url):
    url = urljoin(U.source_url(manifest_url), "update-policy.json")
    with U.open_source(url) as stream:
        raw = stream.read(65537)
    if len(raw) > 65536:
        raise ValueError("版本策略过大")
    return verify(json.loads(raw.decode("utf-8-sig")))


def accept(policy, path):
    verify(policy)
    path = Path(path)
    if path.is_file():
        previous = verify(json.loads(path.read_text(encoding="utf-8")))
        if (policy["revision"] < previous["revision"]
                or policy["revision"] == previous["revision"] and policy != previous):
            raise ValueError("版本策略早于已验证策略，请重试")
    U.atomic_json(path, policy)
    return policy


def required(policy, current):
    verify(policy)
    return (current < policy["minimum_sequence"]
            or policy["allow_rollback"] and current != policy["release"]["sequence"])


def update_available(policy, current):
    verify(policy)
    return policy["release"]["sequence"] > current or required(policy, current)


def permits_downgrade(policy, manifest):
    verify(policy)
    return policy["allow_rollback"] and policy["release"] == manifest
