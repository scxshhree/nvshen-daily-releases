//! Target selection for the saved-primary-role occupation workflow.
use super::{Result, Value, bad, location, n, owned, target, targets::tier};
use std::collections::BTreeSet;

type Seat = (u32, u32);

#[derive(Debug, Clone, Copy)]
pub(crate) struct Policy {
    preferred: u32,
    first_page: u32,
}

impl Policy {
    pub(crate) fn from_role(role: &Value, vip_gate: u8, ordinal: usize) -> Result<Self> {
        let vip = n(role, "vip_lev")?;
        if !(1..=15).contains(&vip_gate) || vip > u32::from(u16::MAX) {
            return Err("自动上宝石的角色 VIP 或分界线未确认".into());
        }
        Ok(Self {
            preferred: if vip >= u32::from(vip_gate) { 3 } else { 2 },
            first_page: (ordinal % 5) as u32 + 1,
        })
    }

    fn rank(&self, row: &Value, taken: &BTreeSet<Seat>) -> Result<Option<(bool, i64, Seat)>> {
        let seat = location(row, false)?;
        let level = tier(row)?;
        let left = n(row, "left_time")?;
        let power = n(row, "power")?;
        if left != 0 || taken.contains(&seat) || (level != self.preferred && level != 1) {
            return Ok(None);
        }
        let page_offset = (seat.0 + 5 - self.first_page) % 5;
        let score = i64::from(power) - i64::from(5 - page_offset) * 100_000_000;
        Ok(Some((level != self.preferred, score, seat)))
    }

    pub(crate) fn inspect<'a>(
        &self,
        state: &Value,
        rooms: &'a [Value],
        taken: &BTreeSet<Seat>,
    ) -> Result<Vec<&'a Value>> {
        if owned(state)? != (0, 0) {
            return Ok(vec![]);
        }
        let mut seen = BTreeSet::new();
        let mut ranked = Vec::new();
        for room in rooms {
            if !seen.insert(location(room, false)?) {
                return Err(bad());
            }
            if let Some(order) = self.rank(room, taken)? {
                ranked.push((order, room));
            }
        }
        ranked.sort_by_key(|(order, _)| *order);
        Ok(ranked.into_iter().map(|(_, room)| room).collect())
    }

    pub(crate) fn eligible(
        &self,
        state: &Value,
        detail: &Value,
        taken: &BTreeSet<Seat>,
    ) -> Result<bool> {
        target(detail)?;
        Ok(owned(state)? == (0, 0) && n(detail, "rid")? == 0
            && self.rank(detail, taken)?.is_some())
    }
}

pub(crate) fn server_group(server: &str) -> &str {
    let shared = server.strip_prefix("ns_").is_some_and(|n|
        n.len() == 3 && n.bytes().all(|c| c.is_ascii_digit())
            && n.parse::<u16>().is_ok_and(|n| (471..=480).contains(&n)));
    if shared { "ns_471-480" } else { server }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(page: u32, hole: u32) -> Value {
        json!({"occupy_page_id":page,"occupy_hole_id":hole})
    }

    fn detail(page: u32, hole: u32, rid: u32, left: u32) -> Value {
        json!({"page_id":page,"hole_id":hole,"rid":rid,"left_time":left,
            "power":10,"name":"Fixture","occupy_begin_time":0})
    }

    #[test]
    fn gemrealm_auto_policy_ranks_vip_tier_then_ordinary_and_rotates_rooms() {
        let rows = [
            detail(1, 1, 0, 0), detail(3, 1, 0, 0), detail(3, 2, 0, 0),
            detail(3, 8, 0, 0), detail(1, 2, 0, 0), detail(1, 8, 0, 0),
        ];
        let taken = BTreeSet::from([(3, 1)]);
        for (vip, want) in [(5, vec![(1, 1), (3, 8), (1, 8)]),
            (4, vec![(3, 2), (1, 2), (3, 8), (1, 8)])] {
            let policy = Policy::from_role(&json!({"vip_lev":vip}), 5, 2).unwrap();
            let rows = policy.inspect(&state(0, 0), &rows, &taken).unwrap();
            assert_eq!(rows.iter().map(|row| location(row, false).unwrap()).collect::<Vec<_>>(), want);
        }
    }

    #[test]
    fn gemrealm_auto_policy_requires_vip_and_confirmed_guardian_leaving_held_pit_alone() {
        assert!(Policy::from_role(&json!({}), 5, 0).is_err());
        assert!(Policy::from_role(&json!({"vip_lev":65536}), 5, 0).is_err());
        assert!(Policy::from_role(&json!({"vip_lev":5}), 16, 0).is_err());
        let policy = Policy::from_role(&json!({"vip_lev":5}), 5, 0).unwrap();
        let taken = BTreeSet::new();
        let guardian = detail(1, 1, 0, 0);
        assert!(policy.eligible(&state(0, 0), &guardian, &taken).unwrap());
        assert!(!policy.eligible(&state(0, 0), &detail(1, 1, 44, 0), &taken).unwrap());
        assert!(!policy.eligible(&state(0, 0), &detail(1, 1, 0, 2), &taken).unwrap());
        assert!(!policy.eligible(&state(1, 2), &guardian, &taken).unwrap());
        assert!(policy.inspect(&state(1, 2), &[guardian.clone()], &taken).unwrap().is_empty());
        assert!(policy.inspect(&state(0, 0), &[guardian.clone(), guardian], &taken).is_err());
    }

    #[test]
    fn gemrealm_auto_policy_only_groups_the_confirmed_server_range() {
        for server in ["ns_471", "ns_478", "ns_480"] {
            assert_eq!(server_group(server), "ns_471-480");
        }
        for server in ["ns_470", "ns_481", "ns_0471", "ns_+471", "other_471"] {
            assert_eq!(server_group(server), server);
        }
    }
}
