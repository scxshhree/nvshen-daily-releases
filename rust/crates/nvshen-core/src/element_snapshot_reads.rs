//! Versioned exact read replay; auxiliary requests never replace original business reads.
use super::*;

#[derive(Clone,Copy)]
pub(super) struct ReadRef<'a>{pub(super) command:u16,pub(super) floor:u64,pub(super) through:u64,
    pub(super) body:&'a [u8],pub(super) wire:&'a [u8]}
impl<'a> From<&'a Read> for ReadRef<'a>{fn from(read:&'a Read)->Self{Self{command:read.command,floor:read.floor,through:read.through,body:&read.body,wire:&read.wire}}}
impl<'a> From<&'a ReadPart> for ReadRef<'a>{fn from(read:&'a ReadPart)->Self{Self{command:read.command,floor:read.floor,through:read.through,body:&read.body,wire:&read.wire}}}
pub(super) struct Ordered<'a>{pub(super) read:ReadRef<'a>,pub(super) command:u16,
    pub(super) absent_primary:bool,pub(super) absent_refresh:bool,pub(super) revalidate:bool}

pub(super) fn ordered<'a>(reads:&'a [Read],commands:&[u16],fallback:bool)->Result<Vec<Ordered<'a>>>{
    if reads.len()!=commands.len(){return Err(bad());}
    let modern=reads.iter().any(|read|!read.preceding.is_empty());
    let mut output=Vec::new();let mut first_formation=true;
    for (ordinal,(read,command)) in reads.iter().zip(commands).enumerate(){
        if read.command!=*command{return Err(bad());}
        let renewal=fallback&&ordinal==8;
        let checkpoint=*command==11025||*command==10300||*command==11211&&first_formation;
        let expected:&[u16]=if !modern{&[]}else if renewal{&[25000,10500,10501,10502,10503]}
            else if *command==10300{&[1199,25000]}else if checkpoint{&[1199]}else{&[]};
        if read.preceding.len()!=expected.len(){return Err(bad());}
        for (part,expected) in read.preceding.iter().zip(expected){
            if part.command!=*expected{return Err(bad());}
            output.push(Ordered{read:part.into(),command:*expected,absent_primary:false,absent_refresh:false,revalidate:renewal||*expected==25000});
        }
        output.push(Ordered{read:read.into(),command:*command,absent_primary:fallback&&ordinal==6,
            absent_refresh:fallback&&ordinal==7,revalidate:false});
        if *command==11211{first_formation=false;}
    }
    Ok(output)
}

/// Full real wire list used to match every post-write auxiliary read to the
/// original Actor's durable control records, including preparation revalidation.
pub(super) fn all(reads:&[Read])->Vec<ReadRef<'_>>{
    let mut output=Vec::new();
    for read in reads{output.extend(read.preceding.iter().map(ReadRef::from));output.push(read.into());}
    output
}
