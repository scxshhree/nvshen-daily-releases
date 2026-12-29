"""Readonly validation and a held rollback fence for Rust's free-gift journal."""
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import struct
import uuid

DDL = "CREATE TABLE usegift_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)"


def _require(value, text="原生自選禮包记录损坏，未替换或回退"):
    if not value:
        raise ValueError(text)


def _uint(value, maximum=0xffffffff, minimum=0):
    _require(type(value) is int and minimum <= value <= maximum)
    return value


def _shape(value, fields):
    _require(type(value) is dict and set(value) == set(fields.split()))


def _same(first, second):
    return json.dumps(first, ensure_ascii=False, sort_keys=True, separators=(",", ":")) == json.dumps(second, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def _bytes(values):
    _require(type(values) is list and len(values) <= 8 * 1024 * 1024)
    return bytes(_uint(value, 255) for value in values)


def _pairs(rows):
    result = {}
    for key, value in rows:
        _require(key not in result)
        result[key] = value
    return result


def _codec_rules():
    from paths import res_path
    from nvshen_bot import Codec
    from usegift_runtime import load_rules
    return Codec(json.loads(Path(res_path("protos.json")).read_text(encoding="utf-8"))), load_rules()


def _fact(codec, value):
    _shape(value, "sequence command body data")
    _uint(value["sequence"], 0xffffffffffffffff, 1)
    command = _uint(value["command"], 65535)
    body = _bytes(value["body"])
    _require(str(command) in codec.recv)
    decoded, used = codec.dec_fields(codec.recv[str(command)], body)
    _require(used == len(body) and _same(decoded, value["data"]))
    return value


def _signed(command):
    return command not in (10300, 16601, 16602, 16603) and command // 100 not in (111, 200)


def _wire(codec, command, values, raw):
    wire = _bytes(raw)
    body = codec.enc_fields(codec.send[str(command)], values)
    frame = struct.pack(">IH", len(body) + 2, command) + body
    if not _signed(command):
        _require(wire == frame)
        return None
    _require(len(wire) >= 6)
    size, code = struct.unpack(">IH", wire[:6])
    end = size + 4
    _require(code == 1197 and 6 <= end <= len(wire) and wire[end:] == frame)
    fields, used = codec.dec_fields(codec.send["1197"], wire[6:end])
    index, time = _uint(fields.get("idx"), minimum=1), _uint(fields.get("time"), minimum=1)
    expected = {"idx": index, "time": time,
                "sign": hashlib.md5(f"{index}{time}{command}DEMO_SIGN_KEY".encode()).hexdigest(),
                "code": (command + (index + 5) % 16) & 65535}
    _require(used == end - 6 and _same(fields, expected))
    return index, time


def _window(codec, role, facts, reads):
    from query_runtime import merge_bag_reply
    _require(type(facts) is list and 0 < len(facts) <= 8192 and type(reads) is list and len(reads) == 4)
    cursor = facts[0]["sequence"] - 1
    for fact in facts:
        _fact(codec, fact)
        _require(fact["sequence"] == cursor + 1)
        cursor = fact["sequence"]
    cursor = facts[0]["sequence"] - 1
    previous, now, bag, assets = None, 0, None, None
    for read, command in zip(reads, (1199, 10500, 10300, 1199)):
        _shape(read, "command floor through body wire")
        _require(type(read["command"]) is int and read["command"] == command and _uint(read["floor"],0xffffffffffffffff) == cursor)
        through = _uint(read["through"], 0xffffffffffffffff, cursor + 1)
        _require(_bytes(read["body"]) == codec.enc_fields(codec.send[str(command)], {}))
        signed = _wire(codec, command, {}, read["wire"])
        if signed:
            index, time = signed
            _require((previous is None or index == previous + 1) and (not now or now <= time < now + 9))
            previous = index
        rows = [fact for fact in facts if cursor < fact["sequence"] <= through]
        _require(rows and rows[-1]["sequence"] == through)
        allowed = {1199: {1199}, 10500: {10500, 10504}, 10300: {10301, 10302}}[command]
        _require(all(row["command"] not in {1199, 10102, 10301, 10302, 10500, 10504} or row["command"] in allowed for row in rows))
        if command == 1199:
            clocks = [row for row in rows if row["command"] == 1199]
            _require(len(clocks) == 1)
            time = _uint(clocks[0]["data"].get("time"), minimum=1)
            _require(time >= now and (not now or (time + 28800) // 86400 == (now + 28800) // 86400))
            now = time
        elif command == 10500:
            supplements = [tuple(row["body"]) for row in rows if row["command"] == 10504]
            _require(len(supplements) == len(set(supplements)))
            bag = merge_bag_reply(10500, [(row["command"], row["data"]) for row in rows if row["command"] in (10500, 10504)])
            _require(bag is not None)
        else:
            roles = [row["data"] for row in rows if row["command"] == 10301]
            wallets = [row["data"] for row in rows if row["command"] == 10302]
            _require(len(roles) == len(wallets) == 1)
            _require((roles[0]["rid"], roles[0]["srv_id"], roles[0]["name"]) == (role["rid"], role["server"], role["name"]))
            assets = wallets[0]
            for key in ("gold", "coin", "lev"):
                _uint(assets.get(key), minimum=1 if key == "lev" else 0)
        cursor = through
    _require(cursor == facts[-1]["sequence"] and bag is not None and assets is not None)
    bag_anchor=next(row["sequence"] for row in facts if row["command"]==10500)
    asset_anchor=next(row["sequence"] for row in facts if row["command"]==10302)
    _require(not any(row["command"] in (10510,10511,10512) and row["sequence"]>bag_anchor
                     or row["command"]==10305 and row["sequence"]>asset_anchor for row in facts))
    snapshot = {"bag": {"volume": bag["volume"], "open_times": bag["open_times"],
                         "items": {str(row["id"]): row for row in sorted(bag["item_list"], key=lambda row: row["id"]) }}, "assets": assets}
    return snapshot, now


def _before(codec, rules, before):
    from usegift_runtime import selection
    _shape(before, "schema attempt run identity account channel role day source options native reads snapshot plan body")
    _require(type(before["schema"]) is int and before["schema"] == 1)
    for key in ("attempt", "run"):
        _require(type(before[key]) is str and uuid.UUID(hex=before[key]).hex == before[key] and int(before[key], 16) != 0)
    role = before["role"]
    _shape(role, "rid server name level")
    _uint(role["rid"], minimum=1)
    _uint(role["level"], 65535)
    _require(all(type(before[key]) is str and before[key] for key in ("account", "channel")) and type(role["server"]) is str and role["server"])
    identity = hashlib.sha256(json.dumps([before["account"], before["channel"], role["rid"], role["server"]], ensure_ascii=True).encode()).hexdigest()
    _require(before["identity"] == identity)
    snapshot, now = _window(codec, role, before["native"], before["reads"])
    _require(_same(snapshot, before["snapshot"]) and type(before["day"]) is int and before["day"] == (now + 28800) // 86400)
    options = before["options"]
    _require(type(options) is dict)
    _require(type(options.get("use", False)) is bool and options.get("use", False) and type(options.get("dry_run", True)) is bool and not options.get("dry_run", True))
    _uint(options.get("max_use", 1), 10, 1)
    sub, group = _uint(options.get("sub_bid", 0), minimum=1), _uint(options.get("sort_id", 1), minimum=1)
    bids = options.get("bids", [39158])
    _require(type(bids) is list and len(bids) == 1 and type(bids[0]) is int and bids[0] == 39158)
    items = snapshot["bag"]["items"]
    gifts = sorted([row for row in items.values() if row["base_id"] == 39158 and row["quantity"] > 0], key=lambda row: row["id"])
    _require(gifts)
    rewards = selection(rules["39158"], sub, group, snapshot["assets"]["lev"])
    plan = {"instance": gifts[0]["id"], "group": group, "rewards": rewards}
    _require(_same(plan, before["plan"]))
    args = [{"name": 1, "value": row["bid"], "str": ""} for row in rewards] + [{"name": 2, "value": group, "str": ""}]
    values = {"id": plan["instance"], "quantity": 1, "args": args}
    _require(_bytes(before["body"]) == codec.enc_fields(codec.send["10515"], values))
    source = before["source"]
    _require(source.get("identity") == identity and type(source.get("rid")) is int and source["rid"] == role["rid"] and source.get("server") == role["server"] and _same(source["source"]["usegift"], options))
    return snapshot, now, values


def validate_record(codec, rules, record):
    from usegift_runtime import confirmed
    _shape(record, "before state version wire ack known")
    before = record["before"]
    snapshot, now, values = _before(codec, rules, before)
    state, version = record["state"], record["version"]
    _uint(version)
    expected = {"reserved": (0, False, False, False), "handed": (1, False, False, False),
                "wire_entered": (2, True, False, False), "ack": (3, True, True, False), "complete": (5, True, True, True)}
    if state == "not_sent" and version in (1, 2):
        expected[state] = (version, False, False, False)
    _require(state in expected and expected[state] == (version, record["wire"] is not None, record["ack"] is not None, record["known"] is not None))
    if record["wire"] is not None:
        wire = record["wire"]
        _shape(wire, "floor body wire")
        _require(_uint(wire["floor"],0xffffffffffffffff) == before["native"][-1]["sequence"] and _bytes(wire["body"]) == _bytes(before["body"]))
        index, time = _wire(codec, 10515, values, wire["wire"])
        previous = next(row for row in reversed(before["reads"]) if _signed(row["command"]))
        old, _ = _wire(codec, previous["command"], {}, previous["wire"])
        _require(index == old + 1 and now <= time < now + 9)
    if record["ack"] is not None:
        ack = _fact(codec, record["ack"])
        _require(ack["command"] == 10515 and ack["sequence"] > record["wire"]["floor"])
    if record["known"] is not None:
        known = record["known"]
        _shape(known, "history after reads facts")
        _require(type(known["history"]) is list and 0 < len(known["history"]) <= 8192)
        cursor = record["wire"]["floor"]
        for fact in known["history"]:
            _fact(codec, fact)
            _require(fact["sequence"] == cursor + 1)
            cursor = fact["sequence"]
        acks = [fact for fact in known["history"] if fact["command"] == 10515]
        _require(len(acks) == 1 and _same(acks[0], record["ack"]) and _same(record["ack"]["data"].get("flag"), 1) and _same(record["ack"]["data"].get("base_id"), 39158))
        after, then = _window(codec, before["role"], known["after"], known["reads"])
        _require(known["after"][-1]["sequence"] == cursor and all(any(_same(fact, row) for row in known["history"]) for fact in known["after"]) and then >= now and (then + 28800) // 86400 == before["day"])
        def bag(value):
            return {"volume": value["bag"]["volume"], "open_times": value["bag"]["open_times"], "item_list": list(value["bag"]["items"].values())}
        plan = before["plan"]
        _require(confirmed(bag(snapshot), bag(after), plan["instance"], plan["rewards"]))
        _require(after["assets"]["gold"] >= snapshot["assets"]["gold"] and after["assets"]["coin"] >= snapshot["assets"]["coin"] and after["assets"]["lev"] == snapshot["assets"]["lev"])
        expected = {"used": 1, "instance": plan["instance"], "quantity": 1, "rewards": plan["rewards"], "before": snapshot, "after": after, "grantsReplay": False}
        _require(_same(expected, known["facts"]))
    return state not in ("complete", "not_sent")


def validate_database(db):
    if db.execute("SELECT 1 FROM sqlite_master WHERE name='story_sweep_attempts_v1' COLLATE NOCASE LIMIT 1").fetchone() is not None:
        raise RuntimeError("账本含原生副本掃蕩记录表，请使用 Tauri 原生更新助手完整核验；旧版工具未替换或回退，原记录保留")
    if db.execute("SELECT 1 FROM sqlite_master WHERE name='guildboss_attempts_v1' COLLATE NOCASE LIMIT 1").fetchone() is not None:
        raise RuntimeError("账本含原生公會Boss记录表，请使用 Tauri 原生更新助手完整核验；旧版安装工具未替换或回退，原记录保留")
    found = db.execute("SELECT name,type,sql FROM sqlite_master WHERE name='usegift_attempts_v1' COLLATE NOCASE").fetchall()
    if not found:
        return
    _require(found == [("usegift_attempts_v1", "table", DDL)])
    _require(db.execute("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name='usegift_attempts_v1'").fetchone()[0] == 0)
    indexes = [(row[1], row[2], row[3], row[4]) for row in db.execute("PRAGMA index_list(usegift_attempts_v1)")]
    _require(indexes == [("sqlite_autoindex_usegift_attempts_v1_1", 1, "pk", 0)])
    codec, rules = _codec_rules()
    ids, pending_roles, blocked = set(), set(), False
    for count, (identity_id, identity, role_key, raw) in enumerate(db.execute("SELECT id,identity,role_key,record_json FROM usegift_attempts_v1 ORDER BY rowid")):
        _require(count < 100000 and type(raw) is str and len(raw.encode()) <= 32 * 1024 * 1024)
        record = json.loads(raw, object_pairs_hook=_pairs, parse_constant=lambda _: (_ for _ in ()).throw(ValueError("非原生数字")))
        pending = validate_record(codec, rules, record)
        before, role = record["before"], record["before"]["role"]
        expected_role = hashlib.sha256(json.dumps([role["rid"], role["server"]], ensure_ascii=True).encode()).hexdigest()
        _require(identity_id == before["attempt"] and identity == before["identity"] and role_key == expected_role and identity_id not in ids)
        ids.add(identity_id)
        if pending:
            _require(role_key not in pending_roles)
            pending_roles.add(role_key)
            blocked = True
    _require(not blocked, "自選禮包有原生未知尝试，原记录保留，未替换或回退")


def _no_redirect(path):
    path = Path(path).absolute()
    for part in (path,) + tuple(path.parents):
        try:
            stat = part.lstat()
        except FileNotFoundError:
            continue
        else:
            _require(not part.is_symlink() and not getattr(stat, "st_file_attributes", 0) & 0x400, "自選禮包来源包含重定向")
    return path


def _mark(path):
    try:
        stat = _no_redirect(path).stat()
    except FileNotFoundError:
        return None
    return stat.st_dev, stat.st_ino


@contextmanager
def _directory_hold(folder):
    if os.name != "nt":
        yield
        return
    import ctypes
    from ctypes import wintypes
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateFileW.argtypes = [wintypes.LPCWSTR,wintypes.DWORD,wintypes.DWORD,ctypes.c_void_p,wintypes.DWORD,wintypes.DWORD,wintypes.HANDLE]
    kernel.CreateFileW.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel.CloseHandle.restype = wintypes.BOOL
    # Same readonly physical directory hold as the native Directory: no DELETE sharing.
    handle = kernel.CreateFileW(str(folder),0x80,3,None,3,0x02000000,None)
    _require(handle not in (None,ctypes.c_void_p(-1).value),"自選禮包原始目录无法保持")
    try:
        yield
    finally:
        kernel.CloseHandle(handle)


@contextmanager
def _source_lock(folder):
    folder = _no_redirect(folder)
    lock_path = _no_redirect(folder / "unattended.lock")
    source_mark = _mark(folder)
    with _directory_hold(folder), open(lock_path, "a+b") as lock:
        lock_mark = _mark(lock_path)
        if os.name == "nt":
            import ctypes
            from ctypes import wintypes
            import msvcrt
            class Overlapped(ctypes.Structure):
                _fields_ = [("Internal", ctypes.c_size_t), ("InternalHigh", ctypes.c_size_t), ("Offset", wintypes.DWORD), ("OffsetHigh", wintypes.DWORD), ("hEvent", wintypes.HANDLE)]
            kernel = ctypes.WinDLL("kernel32", use_last_error=True)
            kernel.LockFileEx.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.DWORD, wintypes.DWORD, wintypes.DWORD, ctypes.POINTER(Overlapped)]
            kernel.LockFileEx.restype = wintypes.BOOL
            overlap = Overlapped()
            _require(kernel.LockFileEx(msvcrt.get_osfhandle(lock.fileno()), 3, 0, 0xffffffff, 0xffffffff, ctypes.byref(overlap)), "原生任务仍持有来源，未替换或回退")
        else:
            import fcntl
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        def lock_bytes():
            lock.seek(0)
            raw=lock.read(4097)
            _require(len(raw)<=4096,"原生来源锁内容过大")
            info=os.fstat(lock.fileno())
            return info.st_size,info.st_mtime_ns,raw
        original_lock=lock_bytes()
        def check():
            _require(_mark(folder) == source_mark and _mark(lock_path) == lock_mark, "原生来源物理身份已变化")
            _require(lock_bytes()==original_lock,"原生来源锁内容已变化")
        check()
        yield check
        check()


@contextmanager
def replacement_guard(folder):
    """Hold source and SQLite locks over both replacement and possible rollback."""
    folder = Path(folder).absolute()
    with _source_lock(folder) as source_check:
        path = _no_redirect(folder / "diamond_spending.sqlite3")
        def sidecars():
            for suffix in ("-journal","-wal","-shm"):
                _no_redirect(str(path)+suffix)
        sidecars()
        mark = _mark(path)
        db = None
        try:
            if mark is not None:
                db = sqlite3.connect(path.as_uri() + "?mode=rw", uri=True, timeout=5)
                db.execute("BEGIN EXCLUSIVE")
                sidecars()
                validate_database(db)
            def recheck():
                sidecars()
                source_check()
                _require(_mark(path) == mark, "原生交易账本物理身份已变化")
                if db is not None:
                    validate_database(db)
            recheck()
            yield recheck
            recheck()
        finally:
            if db is not None:
                db.rollback()
                db.close()
            sidecars()
