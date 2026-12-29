"""Conservative evidence for retrying daily steps that attempted no mutation."""

READ_ONLY = frozenset({
    1197, 1199, 10958, 10300, 10400, 10500, 10501, 11000, 11025,
    13006, 13017, 16400, 16705, 20030, 21008, 21100, 10926, 23606,
    24952, 29331, 29620, 25219, 16601, 28800, 11211,
})


def checkpoint(client):
    from nvshen_bot import GameClient
    if isinstance(client, GameClient) and getattr(client, "_retry_tracking", False):
        return client, client._mutation_epoch
    return None


def unchanged(check, bot):
    return (check is not None and getattr(bot, "cli", None) is check[0]
            and check[0]._mutation_epoch == check[1])


def retry_keys(daily):
    return list(dict.fromkeys(
        row["key"] for row in daily.get("tasks", [])
        if isinstance(row, dict) and isinstance(row.get("key"), str)
        and (row.get("ok") is False and row.get("retryable") is True
             or row.get("deferred") is True)))
