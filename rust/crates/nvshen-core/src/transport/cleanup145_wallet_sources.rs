//! Child of historical cleanup replay; stored projections cannot omit native updates.
use super::*;

pub(super) fn replay(original_value:&Value,frames:&[Packet])->StoredResult<Value> {
    let baseline=frames.iter().find(|packet|packet.command==10302).ok_or_else(err)?;
    if &fact(baseline)!=original_value.get("walletBase").ok_or_else(err)? {return Err(err());}
    let expected=frames.iter().filter(|packet|packet.sequence>baseline.sequence&&matches!(packet.command,10302|10305))
        .collect::<Vec<_>>();
    let listed=list(&original_value["walletUpdates"])?;
    if listed.len()!=expected.len()||listed.iter().zip(&expected).any(|(stored,packet)|*stored!=fact(packet)) {
        return Err(err());
    }
    let mut wallet=crate::assets::Snapshot::full(baseline.sequence,baseline.data.clone());
    for packet in expected {
        match packet.command {10302=>wallet=crate::assets::Snapshot::full(packet.sequence,packet.data.clone()),
            10305=>wallet.apply(packet.sequence,packet.data.as_ref()),_=>return Err(err())}
    }
    let wallet=wallet.data.ok_or_else(err)?;
    if &wallet!=original_value.get("wallet").ok_or_else(err)? {return Err(err());}
    Ok(wallet)
}
