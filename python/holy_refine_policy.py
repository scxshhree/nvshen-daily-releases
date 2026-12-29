"""Decision logic for a single battle-body item's refinement.

This module does not send requests or spend resources.
"""

from collections import Counter
from dataclasses import dataclass


@dataclass(frozen=True)
class Decision:
    action: str
    locks: tuple = ()
    reason: str = ""


def item_state(item):
    """Extract an individual item's saved, pending and count fields."""
    if not isinstance(item, dict) or not isinstance(item.get("holy_eqm_attr"), list) \
            or not isinstance(item.get("extra"), list):
        raise ValueError("战体状态不完整")
    saved, pending, seen = {}, {}, set()
    for row in item["holy_eqm_attr"]:
        if not isinstance(row, dict) or set(row) != {"pos", "attr_id", "attr_val"}:
            raise ValueError("战体属性结构无效")
        pos, ident, value = row["pos"], row["attr_id"], row["attr_val"]
        if (type(pos) is not int or pos not in (1, 2, 101, 102) or pos in seen
                or type(ident) is not int or ident <= 0 or type(value) is not int or value <= 0):
            raise ValueError("战体属性位置或数值无效")
        seen.add(pos)
        (pending if pos >= 100 else saved)[pos - 100 if pos >= 100 else pos] = (ident, value)
    counts = [row.get("extra_v") for row in item["extra"]
              if isinstance(row, dict) and row.get("extra_k") == 10]
    if len(counts) > 1 or any(type(count) is not int or count < 0 for count in counts):
        raise ValueError("战体洗练次数无效")
    return {"count": counts[0] if counts else 0, "saved": saved, "pending": pending}


def _attributes(value, label):
    if not isinstance(value, dict) or any(
        type(pos) is not int or pos not in (1, 2)
        or not isinstance(row, tuple) or len(row) != 2
        or any(type(number) is not int or number <= 0 for number in row)
        for pos, row in value.items()
    ):
        raise ValueError(label + "属性不完整")
    return value


def _matched(attributes, desired):
    remaining = Counter(desired)
    positions = []
    for pos in sorted(attributes):
        ident = attributes[pos][0]
        if remaining[ident]:
            positions.append(pos)
            remaining[ident] -= 1
    return tuple(positions)


def next_step(count, saved, pending, desired, maximums):
    """Return a decision without changing state.

    Desired attributes are a multiset, independent of the two slot positions.
    An unsaved roll never replaces saved attributes unless it adds a desired
    type or has independently verified full values.
    """
    if type(count) is not int or count < 0:
        raise ValueError("洗练次数无效")
    saved = _attributes(saved, "已保存")
    pending = _attributes(pending, "待保存")
    if (not isinstance(desired, (list, tuple)) or len(desired) not in (1, 2)
            or any(type(ident) is not int or ident <= 0 for ident in desired)):
        raise ValueError("请选择一到两条目标属性")
    if set(saved) not in ({1}, {1, 2}) or pending and set(pending) != set(saved):
        raise ValueError("战体属性状态未完整读取")
    if len(desired) > len(saved):
        raise ValueError("目标属性数量超过战体槽位")
    if (not isinstance(maximums, dict)
            or any(type(maximums.get(ident)) is not int or maximums[ident] <= 0
                   for ident in desired)):
        raise ValueError("目标属性满值未确认")

    saved_positions = _matched(saved, desired)
    pending_positions = _matched(pending, desired)
    # Never save a candidate that replaces an already acquired target.
    old_types = Counter(saved[pos][0] for pos in saved_positions)
    new_types = Counter(pending[pos][0] for pos in pending_positions)
    if (len(saved_positions) == len(desired)
            and all(saved[pos][1] == maximums[saved[pos][0]] for pos in saved_positions)):
        return Decision("done", reason="目标属性已满值")
    if len(pending_positions) > len(saved_positions) and not old_types - new_types:
        return Decision("save", reason="发现更多目标属性")
    if (len(pending_positions) == len(desired)
            and all(pending[pos][1] == maximums[pending[pos][0]]
                    for pos in pending_positions)):
        return Decision("save", reason="目标属性已达到满值")

    if len(saved_positions) == len(desired):
        if count >= 36:
            return Decision("roll", saved_positions, "锁定目标属性并洗出满值")
        return Decision("roll", (), "不保存新结果，累计次数")
    return Decision("roll", saved_positions, "寻找尚缺的目标属性")
