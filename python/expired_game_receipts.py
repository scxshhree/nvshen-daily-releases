"""Archive expired game operations without classifying them as settled."""

from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import tempfile

from historical_other_terminal import EXPIRED_AUTHORITY, build, validate

DAY = 86400
OFFSET = 28800


@contextmanager
def receipt_lock(path):
    lock = path.with_suffix(".lock")
    try:
        handle = lock.open("xb")
    except FileExistsError:
        yield False
        return
    try:
        yield True
    finally:
        handle.close()
        lock.unlink()


def backup_original(path, raw):
    digest = hashlib.sha256(raw).hexdigest()
    folder = path.parent / "expired"
    folder.mkdir(exist_ok=True)
    target = folder / f"{path.stem}-{digest}.json"
    if target.exists():
        if target.read_bytes() != raw:
            raise ValueError("Expired receipt backup differs from its original")
        return digest
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=folder, delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(raw)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, target)
    finally:
        if temporary is not None and temporary.exists():
            temporary.unlink()
    return digest


def _pass_expired(token, touched, now):
    return (0 < token["end_time"] < now
            and token["day"] < (now + OFFSET) // DAY and now - touched > DAY)


def _activation_journal(path, role, token):
    matches = []
    for source in (path.parent / "evidence" / path.stem).glob("*.json"):
        event_log = json.loads(source.read_bytes())
        plan = event_log["plan"]
        if (event_log["role"] != list(role) or plan["query"] != token["query"]
                or plan["group"] != token["group"]):
            continue
        events = event_log["events"]
        if events and events[0].get("kind") == "reserved" and events[0].get("token") == token:
            matches.append((event_log, events))
    if len(matches) != 1:
        return None
    log, events = matches[0]
    started, ended, cost = events[0]["serverTime"], events[-1]["serverTime"], log["plan"]["cost"]
    if (type(started) is not int or type(ended) is not int or not 0 < started <= ended
            or (started + OFFSET) // DAY != token["day"] or type(cost) is not int or cost <= 0):
        return None
    return started, ended, cost, log.get("ledgerId")


def archive_pass(gate, now=None):
    """Close an exact expired pass receipt and exempt only its linked debit."""
    from pass_unlock import _validate, _write_evidence, receipt_path

    now = gate.clock() if now is None else now
    if type(now) is not int or not 1600000000 <= now <= 4102444800:
        raise ValueError("Pass archive clock not verified")
    binding = gate.account["primary_role"]
    role = (binding["rid"], binding["srv_id"])
    path = receipt_path(role)
    if not path.is_file():
        return None
    with receipt_lock(path) as locked:
        if not locked:
            return None
        raw = path.read_bytes()
        value = _validate(json.loads(raw), role)
        pending = value["pending"]
        if pending is None:
            # Repair a rolled-back ledger transaction only from our own archived preimage.
            previous = [row for row in value.get("administrativeDispositions", [])
                        if row["authority"] == EXPIRED_AUTHORITY]
            if not previous:
                return None
            terminal = previous[-1]
            if terminal["original"]["stage"] != "activate":
                return None
            digest = terminal["originalSha256"]
            prior = path.parent / "expired" / f"{path.stem}-{digest}.json"
            old = prior.read_bytes()
            if (hashlib.sha256(old).hexdigest() != digest
                    or _validate(json.loads(old), role)["pending"] != terminal["original"]):
                raise ValueError("Expired pass archive lost its original receipt")
            token = terminal["original"]
        else:
            token = pending
            if not _pass_expired(token, int(path.stat().st_mtime), now):
                return None
            terminal = build(token, raw, authority=EXPIRED_AUTHORITY)

        def close_receipt():
            if pending is not None:
                backup_original(path, raw)
                updated = dict(value, pending=None, administrativeDispositions=[
                    *value.get("administrativeDispositions", []), terminal])
                _write_evidence(path, _validate(updated, role))

        if token["stage"] == "claim":
            close_receipt()
            return {"kind": "pass", "stage": "claim", "day": token["day"],
                    "receiptSha256": terminal["originalSha256"]}
        journal = _activation_journal(path, role, token)
        if journal is None:
            return None
        started, ended, cost, ledger_id = journal
        if not _pass_expired(token, ended, now):
            return None
        with gate.database() as db:
            rows = db.execute("""SELECT id,state,updated,spent FROM entries
                WHERE identity=? AND category='pass' AND day=? AND reserved=?
                  AND state IN ('pending','accounted') AND ABS(created-?)<=5
                  AND (? IS NULL OR id=?)""",
                (gate.identity, token["day"], cost, started, ledger_id, ledger_id)).fetchall()
            if len(rows) != 1:
                return None
            ident, state, updated_at, spent = rows[0]
            if now - updated_at <= DAY or (state == "accounted" and spent != cost):
                return None
            archived = db.execute("SELECT receipt_hash FROM expired_pass_archives WHERE id=?",
                                  (ident,)).fetchone()
            if archived is not None:
                if archived[0] != terminal["originalSha256"] or pending is not None:
                    raise ValueError("Expired pass debit archive does not match receipt")
                return None
            close_receipt()
            db.execute("INSERT INTO expired_pass_archives VALUES (?,?,?,?,?,?,?)",
                       (ident, gate.identity, token["day"], cost, state,
                        terminal["originalSha256"], now))
        return {"kind": "pass", "stage": "activate", "day": token["day"], "reserved": cost,
                "originalAccountingState": state, "receiptSha256": terminal["originalSha256"]}


def archive_dispatch(gate, now):
    """Keep old accounted refreshes intact while allowing a new day's refresh."""
    day = gate.day()
    if type(now) is not int or not 1600000000 <= now <= 4102444800 or day != (now + OFFSET) // DAY:
        raise ValueError("Dispatch archive clock not verified")
    with gate.database() as db:
        if not db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='resolution_audit'").fetchone():
            return None
        rows = db.execute("""SELECT e.id,e.day,e.updated FROM entries e
            JOIN resolution_audit r ON r.entry_id=e.id AND r.identity=e.identity
            WHERE e.identity=? AND e.category='dispatch' AND e.state='accounted'
              AND e.reserved=30 AND e.spent=30 AND e.income=0 AND e.day < ?
              AND e.updated < ? AND e.created <= e.updated
              AND r.original_state='pending' AND r.resolution='accounted' AND r.reserved=30
              AND r.created=e.updated
              AND NOT EXISTS (SELECT 1 FROM expired_dispatch_archives a WHERE a.id=e.id)""",
            (gate.identity, day, now - DAY)).fetchall()
        db.executemany("INSERT INTO expired_dispatch_archives VALUES (?,?,?,?,?,?)",
                       [(ident, gate.identity, old_day, 30, updated, now)
                        for ident, old_day, updated in rows])
    if rows:
        return {"kind": "dispatch", "reserved": 30, "count": len(rows),
                "days": [row[1] for row in rows],
                "settlementEstablished": False, "replayAllowed": False}
    return None


def archive_gem(role, now, read_state, read_busy, check=None, *, watched_settings=None):
    """End a stale operation after a fresh idle/current-state readback."""
    import gem_care as GC
    import gemrealm_run as G
    from unattended_runtime import atomic_json

    identity = [role["rid"], role["srv_id"]]
    key = hashlib.sha256(json.dumps(identity).encode()).hexdigest()
    path = GC.RECEIPT_DIR / (key + ".json")
    if not path.is_file() or type(now) is not int or not 1600000000 <= now <= 4102444800:
        return None
    with receipt_lock(path) as locked:
        if not locked:
            return None
        raw = path.read_bytes()
        value = json.loads(raw)
        token = value.get("pending")
        settings = token.get("settings") if isinstance(token, dict) else None
        if (value.get("schema") != 1 or value.get("role") != identity
                or not isinstance(value.get("losses"), list) or not isinstance(token, dict)
                or set(token) != {"day", "state", "settings"}
                or not isinstance(settings, dict)):
            return None
        if watched_settings is None:
            if settings.get("assassinate") is not False:
                return None
        elif settings.get("assassinate") is not True or settings != watched_settings:
            return None
        touched = int(path.stat().st_mtime)
        day = token["day"]
        if (type(day) is not int or day <= 0 or (touched + OFFSET) // DAY != day
                or day >= (now + OFFSET) // DAY or now - touched <= DAY):
            return None
        old = G.state(token["state"])
        if watched_settings is None and (old["occupy_page_id"] or old["occupy_hole_id"]):
            return None
        current = read_state()
        if watched_settings is None and (current["occupy_page_id"] or current["occupy_hole_id"]):
            return None
        if (read_busy() != {"is_in_combat": 0} or read_state() != current
                or read_busy() != {"is_in_combat": 0}):
            return None
        if check is not None:
            check()
        reader_day = (now + OFFSET) // DAY
        if path.read_bytes() != raw:
            raise ValueError("Old gem receipt changed during readback")
        existing = value.get("lastExpiredPending")
        if existing is not None:
            validate(existing)
        terminal = build(token, raw, authority=EXPIRED_AUTHORITY)
        backup_original(path, raw)
        atomic_json(path, dict(value, pending=None, lastExpiredPending=terminal))
        return {"kind": "gem", "day": day, "readerDay": reader_day,
                "receiptSha256": terminal["originalSha256"], "settlementEstablished": False}


def archive_current(reader, *, errors=None, watched_settings=None):
    from gemrealm_run import state
    from query_runtime import validate_fields

    client = reader.cli
    now = client.now()
    role = dict(reader.bot.role)
    day = (now + OFFSET) // DAY

    def check():
        reader.check()
        if (reader.bot.role != role or getattr(client, "_transport_err", None)
                or (client.now() + OFFSET) // DAY != day):
            raise ValueError("Archive session, role or server day changed")

    def read_state():
        check()
        value = reader.send(30704, {}, secs=8)
        validate_fields(client.codec.recv["30704"], value)
        return state(value)

    def read_busy():
        check()
        return reader.send(20030, {}, secs=8)

    operations = (
        ("pass", lambda: archive_pass(client._budget_gate, now)),
        ("gem", lambda: archive_gem(role, now, read_state, read_busy, check,
                                   watched_settings=watched_settings)),
    )
    results = []
    for kind, operation in operations:
        check()
        try:
            result = operation()
        except (OSError, ValueError, RuntimeError, KeyError, TypeError, AttributeError, sqlite3.Error) as error:
            if errors is None:
                raise
            errors.append({"kind": kind, "errorType": type(error).__name__})
        else:
            if result is not None:
                results.append(result)
    check()
    return results
