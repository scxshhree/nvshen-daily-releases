#!/usr/bin/env python3
"""Parse sys/net/proto_mate.lua (Proto.send / Proto.recv) into JSON.

Table shape:
    Proto.send = {
      [10515] = {
        {name='id', type='uint32'},
        {name='args', type='array', fields={ {name='name', type='uint8'}, ... }},
      },
      ...
    }
"""
import re, json, sys

SRC = r"..\src_lua\sys\net\proto_mate.lua"
OUT = r".\protos.json"


def dec(b):
    for enc in ("utf-8", "gb18030"):
        try:
            return b.decode(enc)
        except Exception:
            pass
    return b.decode("utf-8", "replace")


def parse(s, i=0):
    """Parse one Lua value starting at s[i]; returns (value, next_index)."""
    while i < len(s) and s[i] in " \t\r\n,":
        i += 1
    if s.startswith("--", i):                     # line comment
        j = s.find("\n", i)
        return parse(s, len(s) if j < 0 else j + 1)
    if s.startswith("[[", i):
        j = s.index("]]", i + 2)
        return s[i + 2:j], j + 2
    if s[i] == "{":
        i += 1
        arr, table = [], {}
        while True:
            while i < len(s) and s[i] in " \t\r\n,":
                i += 1
            if s.startswith("--", i):
                j = s.find("\n", i); i = len(s) if j < 0 else j + 1; continue
            if s[i] == "}":
                return (table if table else arr), i + 1
            if s[i] == "[" and not s.startswith("[[", i):
                key, i = parse(s, i + 1)
                while s[i] in " \t\r\n": i += 1
                assert s[i] == "]"
                i += 1
                while s[i] in " \t\r\n": i += 1
                assert s[i] == "="
                val, i = parse(s, i + 1)
                table[key] = val
                continue
            m = re.match(r"([A-Za-z_]\w*)\s*=", s[i:])
            if m:
                key = m.group(1)
                i += m.end()
                val, i = parse(s, i)
                table[key] = val
                continue
            val, i = parse(s, i)
            arr.append(val)
    if s[i] == "'" or s[i] == '"':
        q = s[i]
        j, chars = i + 1, []
        while s[j] != q:
            if s[j] == "\\":
                j += 1
                chars.append({"n": "\n", "r": "\r", "t": "\t"}.get(s[j], s[j]))
            else:
                chars.append(s[j])
            j += 1
        return "".join(chars), j + 1
    m = re.match(r"-?\d+(?:\.\d+)?", s[i:])
    if m:
        number = m.group(0)
        return (float(number) if "." in number else int(number)), i + m.end()
    m = re.match(r"[A-Za-z_][\w\.]*", s[i:])
    if m:
        return m.group(0), i + m.end()
    raise ValueError(f"cannot parse at {i}: {s[i:i+60]!r}")


def main():
    s = dec(open(SRC, "rb").read())
    out = {}
    for section in ("Proto.send", "Proto.recv"):
        m = re.search(re.escape(section) + r"\s*=\s*\{", s)
        if not m:
            print("missing", section); continue
        val, end = parse(s, m.end() - 1)
        out[section.split(".")[1]] = val
        print(f"{section}: {len(val)} cmds")
    json.dump(out, open(OUT, "w", encoding="utf-8"), ensure_ascii=False, indent=1)
    print("wrote", OUT)
    # sanity
    print("send[1197] =", json.dumps(out["send"].get(1197), ensure_ascii=False))
    print("send[30103]=", json.dumps(out["send"].get(30103), ensure_ascii=False))
    print("send[10802]=", json.dumps(out["send"].get(10802), ensure_ascii=False))


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
