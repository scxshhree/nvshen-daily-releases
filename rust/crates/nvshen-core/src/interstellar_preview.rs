//! Original dry run reads cycle/map only. No hero bag or replay permission.
use super::*;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Preview{pub(crate) cycle:Cycle,pub(crate) map:MapState,pub(crate) time:u32,pub(crate) cursor:u64}
pub(crate) const PREVIEW_COMMANDS:[u16;5]=[1199,28602,28603,28602,1199];
pub(crate) fn preview(codec:&Codec,packets:&[Packet],reads:&[Read])->Result<Preview>{
    if reads.len()!=PREVIEW_COMMANDS.len()||packets.is_empty(){return Err(bad());}
    let mut cursor=reads[0].floor;let mut cycle=None;let mut map=None;let mut map_at=0;let mut time=None;let mut signed=None;
    for(read,command)in reads.iter().zip(PREVIEW_COMMANDS){
        if read.command!=command||read.floor!=cursor||read.through<=cursor||read.body!=codec.encode(command,&json!({})).map_err(|_|bad())?{return Err(bad());}
        if let Some(next)=outbound(codec,command,&read.wire,&read.body)?{if let Some((index,at))=signed{if next.0!=index+1||next.1<at{return Err(bad());}}signed=Some(next);}
        let mut reply=None;
        for packet in packets.iter().filter(|packet|packet.sequence>read.floor&&packet.sequence<=read.through){
            if cursor.checked_add(1)!=Some(packet.sequence){return Err(bad());}cursor=packet.sequence;let value=native(codec,packet)?;
            if packet.command==command{if reply.replace((packet.sequence,value.clone())).is_some(){return Err(bad());}}
            else if !matches!(packet.command,28606|28624|28618|28626){return Err(bad());}
        }
        if cursor!=read.through{return Err(bad());}let(sequence,value)=reply.ok_or_else(bad)?;
        match command{
            1199=>{let next=number(&value,"time")?;if time.is_some_and(|before|next<before){return Err(bad());}time=Some(next);},
            28602=>{if cycle.as_ref().is_some_and(|before|before!=&value){return Err(bad());}cycle=Some(value);},
            28603=>{map=Some(MapState::parse(value)?);map_at=sequence;},
            _=>return Err(bad()),
        }
    }
    let map=map.ok_or_else(bad)?;let time=time.ok_or_else(bad)?;
    for packet in packets.iter().filter(|packet|packet.sequence>map_at){let value=native(codec,packet)?;match packet.command{
        28606=>{if value["floor"]!=map.floor||value["line"]!=map.line||value["index"]!=map.index{return Err(bad());}for tile in array(value,"tile_list")?{if &map.tile(number(tile,"line")?,number(tile,"index")?)?.raw!=tile{return Err(bad());}}},
        28624=>if value["is_can_reward"]!=map.can_reward as u8||value["is_reward"]!=map.claimed as u8{return Err(bad());},
        _=>{},
    }}
    if packets.last().map(|packet|packet.sequence)!=Some(cursor)||packets.first().map(|packet|packet.sequence)!=Some(reads[0].floor+1){return Err(bad());}
    Ok(Preview{cycle:Cycle::parse(cycle.ok_or_else(bad)?,i64::from(time))?,map,time,cursor})
}
