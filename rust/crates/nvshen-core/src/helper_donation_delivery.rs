//! Only fixed donation rewards may be incomplete. Every other category keeps
//! its original full delivery equation; a shared-currency deficit is ambiguous.
use super::*;
pub(super) struct Delivery {pub(super) actual:BTreeMap<u32,u64>,pub(super) replay_awards:BTreeMap<u32,u64>,pub(super) unresolved:bool}
pub(super) fn observe(before:&Snapshot,after:&Snapshot,report:&NativeReport,fixed:&BTreeMap<u32,u64>,ack:&BTreeMap<u32,u64>,donations:u32)->Result<Delivery> {
    let mut other=BTreeMap::new();let mut donation_ack=BTreeMap::new();
    for (index,category) in report.categories().iter().enumerate() {
        for item in &category.items {add(if index==4{&mut donation_ack}else{&mut other},item.bid,u64::from(item.amount))?;}
    }
    let mut actual=BTreeMap::new();
    for bid in [10u32,16u32] {
        let previous=if bid==10 {n(&before.assets,"guild")?}else if before.guild.is_null(){0}else{n(&before.guild,"exp")?};
        let next=if bid==10 {n(&after.assets,"guild")?}else if after.guild.is_null(){0}else{n(&after.guild,"exp")?};
        let received=u64::from(next.checked_sub(previous).ok_or_else(bad)?);let other_required=other.get(&bid).copied().unwrap_or(0);let donation_required=fixed.get(&bid).copied().unwrap_or(0);
        let total=other_required.checked_add(donation_required).ok_or_else(bad)?;
        if received<other_required||received>total {return Err(bad());}
        // With overlapping contribution/exp producers the aggregate cannot
        // attribute a shortage uniquely to donation; do not invent a prefix.
        if received<total&&other_required>0 {return Err(bad());}
        let donated=received.checked_sub(other_required).ok_or_else(bad)?;if donated>0{actual.insert(bid,donated);}
    }
    let row=&report.categories()[4];
    let unresolved=donation_ack!=*fixed||actual!=*fixed||donations>0&&(!row.enabled||!row.successful);
    let mut replay_awards=ack.clone();
    // Replace only this category's two fixed resource amounts with observed
    // delivery. ACK stays unchanged in evidence; no missing award is fabricated.
    for bid in [10u32,16u32] {
        let expected=ack.get(&bid).copied().unwrap_or(0).checked_sub(donation_ack.get(&bid).copied().unwrap_or(0)).ok_or_else(bad)?
            .checked_add(actual.get(&bid).copied().unwrap_or(0)).ok_or_else(bad)?;
        if expected==0 {replay_awards.remove(&bid);}else{replay_awards.insert(bid,expected);}
    }
    Ok(Delivery {actual,replay_awards,unresolved})
}
