"""Compatibility entry for the native route now displayed as 星際開拓.

The hotfixed hall controller routes the old entry to sender28601. It no longer
opens the old expedition windows or uses their difficulty/challenge protocols.
The canonical implementation, settings and battle validation live in auto_play
and planes_runtime. This module must never send the retired expedition commands.
"""


def _mk_heroexpedit():
    from auto_play import _mk_interstellar3
    return _mk_interstellar3()


def main(argv=None):
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--role", required=True, help="Exact saved main display name")
    parser.add_argument("--probe", action="store_true", help="Read the current map only")
    parser.add_argument("--dry", action="store_true")
    parser.add_argument("--execute", action="store_true")
    parser.add_argument("--diff", type=int)
    args = parser.parse_args(argv)
    if args.diff is not None:
        parser.error("星際開拓不使用旧遠征难度，未登录或操作")
    if args.execute and (args.probe or args.dry):
        parser.error("只读查看和执行不能同时选择")
    import account_dialog
    from offline_login3 import OfflineLogin
    from saved_role_account import select_primary_role
    import task_config
    rows = [row for row in account_dialog.load_accounts()
            if row.get("enabled") is True
            and (row.get("primary_role") or {}).get("name") == args.role]
    if len(rows) != 1:
        raise ValueError("所选大号必须与一个保存账号精确匹配")
    row, bot, login = rows[0], None, None
    try:
        login = OfflineLogin(row["account"], row["password"], log=lambda _: None,
                             channel=row["channel"])
        roles = login.fetch_roles(row["primary_role"]["srv_id"])
        bot = login.connect(select_primary_role(roles, row["primary_role"]))
        if bot is None:
            raise RuntimeError("角色进服未确认")
        params = task_config.load_params()
        params["interstellar"] = dict(params["interstellar"], dry_run=not args.execute)
        result = _mk_heroexpedit().run(bot, {
            "params": params, "log": print, "stop": lambda: False})
        print(result.detail)
        return 0 if result.ok else 1
    finally:
        if bot is not None:
            bot.close()
        pending = getattr(login, "_pending_cli", None)
        if pending is not None:
            pending.close()


if __name__ == "__main__":
    raise SystemExit(main())
