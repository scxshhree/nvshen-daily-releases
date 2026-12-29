"""Administrative endings for historical receipts; never gameplay settlement."""

from copy import deepcopy
from datetime import datetime
import hashlib
import re

DISPOSITION = "abandonedUnknownNotConfirmed"
EXPIRED_AUTHORITY = "automatic-expired-2026-11-27"
FIELDS = {"disposition", "settlementEstablished", "replayAllowed", "authority",
          "recordedAt", "originalSha256", "original"}


def validate(value):
    if (not isinstance(value, dict) or set(value) != FIELDS
            or value["disposition"] != DISPOSITION
            or value["settlementEstablished"] is not False
            or value["replayAllowed"] is not False
            or value["authority"] not in ("user-authorized-2026-11-18", EXPIRED_AUTHORITY)
            or not isinstance(value["recordedAt"], str) or not value["recordedAt"]
            or not isinstance(value["originalSha256"], str)
            or not re.fullmatch(r"[a-f0-9]{64}", value["originalSha256"])
            or not isinstance(value["original"], dict) or not value["original"]):
        raise ValueError("历史交易人工终止记录无效")
    return value["original"]


def build(original, raw, *, authority="user-authorized-2026-11-18"):
    value = {"disposition": DISPOSITION, "settlementEstablished": False,
             "replayAllowed": False, "authority": authority,
             "recordedAt": datetime.now().astimezone().isoformat(),
             "originalSha256": hashlib.sha256(raw).hexdigest(),
             "original": deepcopy(original)}
    validate(value)
    return value


def pending_archive(document, validate_pending):
    rows = document.get("administrativeDispositions", [])
    if (not isinstance(rows, list) or not rows or len(rows) > 1000) and "administrativeDispositions" in document:
        raise ValueError("历史交易人工终止清单无效")
    for row in rows:
        original = validate(row)
        if validate_pending(original) is False:
            raise ValueError("历史交易人工终止记录中的原请求无效")
    return rows


def operation_terminal(value, status_key, identity):
    """Recognize an exact ended operation, without treating it as confirmed."""
    if value.get(status_key) != DISPOSITION:
        return False
    original = validate(value.get("administrativeDisposition"))
    if (original.get(status_key) != "pending" or original.get("identity") != identity
            or original.get("schema") != 1
            or {key: item for key, item in value.items()
                if key not in (status_key, "administrativeDisposition")}
            != {key: item for key, item in original.items()
                if key not in (status_key, "administrativeDisposition")}):
        raise ValueError("历史交易人工终止记录与原操作不符")
    return True
