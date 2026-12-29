"""Read-only, exact-role selection from existing private account stores."""

import json


def _read(path):
    with open(path, encoding="utf-8-sig") as stream:
        return json.load(stream)


def account_for_role(role_name, server, accounts_path, roles_path):
    roles = _read(roles_path)
    accounts = _read(accounts_path)
    if isinstance(accounts, dict):
        accounts = accounts.get("accounts")
    if not isinstance(roles, dict) or not isinstance(accounts, list):
        raise ValueError("Invalid saved-account store")
    from credential_store import decode_accounts
    accounts = decode_accounts(accounts)
    candidates = set()
    for account, entry in roles.items():
        if not isinstance(entry, dict) or not isinstance(entry.get("roles"), list):
            raise ValueError("Invalid cached role list")
        for role in entry["roles"]:
            if (isinstance(role, dict) and role.get("name") == role_name
                    and (role.get("srv") or role.get("srv_id")) == server):
                candidates.add(account)
    matches = [row for row in accounts if isinstance(row, dict)
               and row.get("account") in candidates
               and isinstance(row.get("password"), str) and row["password"]]
    if len(matches) != 1:
        raise RuntimeError("Saved role must match exactly one account; no fallback attempted")
    return matches[0]


def select_primary_role(roles, binding=None):
    """A pinned main role must be returned fresh; never substitute an alt."""
    if not isinstance(roles, list) or not roles:
        raise ValueError("没有可确认的角色")
    if any(not isinstance(row, dict) or type(row.get("lev")) is not int or row["lev"] < 0
           for row in roles):
        raise ValueError("角色等级信息无效，未自动选角")
    if binding is None:
        return max(roles, key=lambda row: row["lev"])
    if (not isinstance(binding, dict) or type(binding.get("rid")) is not int or binding["rid"] <= 0
            or not isinstance(binding.get("srv_id"), str) or not binding["srv_id"]
            or not isinstance(binding.get("name"), str) or not binding["name"]):
        raise ValueError("保存的大号身份不完整，未自动选角")
    matches = [row for row in roles if all(row.get(key) == binding[key]
                                         for key in ("rid", "srv_id", "name"))]
    if len(matches) != 1:
        raise ValueError("本次未唯一返回已绑定角色，未进入其他角色")
    return matches[0]


def session_is_live(bot):
    """Local transport state only; never sends or reconnects a shared session."""
    client = getattr(bot, "cli", None)
    sock = getattr(client, "sock", None)
    if sock is None or getattr(client, "_transport_err", None):
        return False
    try:
        fd = sock.fileno()
        return type(fd) is int and fd >= 0
    except (AttributeError, OSError, ValueError):
        return False


def _known_channel(value):
    import channels as CH
    if not isinstance(value, str) or not value.strip():
        return None
    value = value.strip().lower()
    return value if value in CH.CHANNELS else CH.ALIASES.get(value)


def shared_login_session(bots, account, channel, binding):
    """Reuse one authenticated exact-main session, or refuse a risky duplicate."""
    requested_channel = _known_channel(channel)
    if channel and requested_channel is None:
        raise RuntimeError("所选渠道身份未确认，未重复登录")
    candidates = []
    seen = set()
    for bot in bots:
        if bot is None or id(bot) in seen:
            continue
        seen.add(id(bot))
        login = getattr(bot, "ol", None)
        current_account = getattr(login, "account", None)
        current_channel = _known_channel(getattr(getattr(login, "ch", None), "id", None))
        role = getattr(bot, "role", None)
        same_role = (isinstance(binding, dict) and isinstance(role, dict)
                     and all(role.get(key) == binding.get(key) for key in ("rid", "srv_id", "name")))
        if current_account != account:
            if same_role and (current_channel is None or current_channel == requested_channel):
                raise RuntimeError("已有角色连接的账号归属未确认，未重复登录")
            continue
        if current_channel is None or requested_channel is None:
            raise RuntimeError("已有同账号连接的渠道未确认，未重复登录")
        if current_channel != requested_channel:
            continue
        candidates.append(bot)
    if not candidates:
        return None
    if len(candidates) != 1:
        raise RuntimeError("存在多个同账号会话，请先在原窗口断开重复连接")
    bot = candidates[0]
    role = getattr(bot, "role", None)
    if (not isinstance(binding, dict) or type(binding.get("rid")) is not int or binding["rid"] <= 0
            or not isinstance(binding.get("srv_id"), str) or not binding["srv_id"]
            or not isinstance(binding.get("name"), str) or not binding["name"]
            or not isinstance(role, dict) or type(role.get("rid")) is not int
            or any(role.get(key) != binding[key] for key in ("rid", "srv_id", "name"))):
        raise RuntimeError("同账号会话不是所选绑定大号，请先在原窗口断开或重新选角")
    if not session_is_live(bot):
        raise RuntimeError("已有同账号会话已失效，请先在原窗口重新连接")
    return bot
