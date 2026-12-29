//! Bounded success-only reuse of pure proof validation for exact canonical bytes.
//! No connections, paths, parsed records, identities, owners or permits are kept.
use std::{collections::VecDeque, sync::Mutex};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Family {
    TrialTraining,
    AdditionalPlay,
    AdditionalPlayBefore,
    ShopPurchase,
    ShopPurchaseBefore,
    GuildModes,
    GuildModesBefore,
    HomeProgression,
    HomeProgressionBefore,
    Interstellar,
    InterstellarBefore,
    Labyrinth,
    LabyrinthBefore,
    DailyDrawRecheck,
    FreeDungeon,
    RecruitNonpaid,
    ArenaBattle,
    EndlessBattle,
    GuildBattle,
    EquipmentQuote,
    EquipmentSettlement,
    ElementFree,
    HeavenFree,
}
struct Entries {
    bytes: usize,
    items: VecDeque<(Family, Box<str>)>,
}
struct Cache {
    entries: Mutex<Entries>,
    max_bytes: usize,
    max_items: usize,
}
impl Cache {
    const fn new(max_bytes: usize, max_items: usize) -> Self {
        Self {
            entries: Mutex::new(Entries {
                bytes: 0,
                items: VecDeque::new(),
            }),
            max_bytes,
            max_items,
        }
    }
    fn validate<E>(
        &self,
        family: Family,
        raw: &str,
        proof: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        // A poisoned/unavailable cache is only a miss. Validation occurs without its
        // mutex, so recursive proof work and other accounts never wait on replay.
        if self.entries.lock().ok().is_some_and(|held| {
            held.items
                .iter()
                .any(|(kind, bytes)| *kind == family && bytes.as_ref() == raw)
        }) {
            return Ok(());
        }
        proof()?;
        if raw.len() > self.max_bytes || self.max_items == 0 {
            return Ok(());
        }
        if let Ok(mut held) = self.entries.lock() {
            if held
                .items
                .iter()
                .any(|(kind, bytes)| *kind == family && bytes.as_ref() == raw)
            {
                return Ok(());
            }
            while held.items.len() >= self.max_items || held.bytes > self.max_bytes - raw.len() {
                if let Some((_, old)) = held.items.pop_front() {
                    held.bytes -= old.len();
                } else {
                    break;
                }
            }
            held.bytes += raw.len();
            held.items.push_back((family, raw.into()));
        }
        Ok(())
    }
}
static CACHE: Cache = Cache::new(128 * 1024 * 1024, 512);
/// Callers first deserialize and require encode(record)==raw on every read.
/// The fixed family validator may depend only on those bytes and bundled rules.
pub(super) fn validate<E>(
    family: Family,
    raw: &str,
    proof: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    if crate::migration_lineage::active(){return proof();}
    // Large exploration histories otherwise displace unrelated daily proofs on every scan.
    #[cfg(all(windows,target_pointer_width="64"))]
    if family == Family::InterstellarBefore {
        // Only the current attempt needs its snapshot repeatedly across transitions.
        static SNAPSHOTS: Cache = Cache::new(8 * 1024 * 1024, 16);
        return SNAPSHOTS.validate(family, raw, proof);
    }
    #[cfg(all(windows,target_pointer_width="64"))]
    if family == Family::Interstellar {
        static STAR: Cache = Cache::new(192 * 1024 * 1024, 512);
        return STAR.validate(family, raw, proof);
    }
    CACHE.validate(family, raw, proof)
}
#[cfg(test)]
#[path = "economic_pure_proof_cache_tests.rs"]
mod tests;
