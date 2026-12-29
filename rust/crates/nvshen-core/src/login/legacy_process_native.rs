//! One fresh complete SystemProcessInformation buffer per call, with ToolHelp fallback.
//! Layout/semantics are from Microsoft's winternl NtQuerySystemInformation documentation.
use std::collections::BTreeSet;
use std::ffi::c_void;
const INITIAL:usize=1024*1024;
const MAXIMUM:usize=16*1024*1024;
const RETRIES:usize=5;
const LENGTH_MISMATCH:i32=0xC0000004u32 as i32;
const BUFFER_TOO_SMALL:i32=0xC0000023u32 as i32;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
enum Invalid{Unavailable,Status,Length,Allocation,Records,Name}
type Result<T>=std::result::Result<T,Invalid>;
#[repr(C)]struct UnicodeString{length:u16,maximum_length:u16,buffer:usize}
#[repr(C)]struct ProcessInformation{
    next:u32,threads:u32,reserved1:[u8;48],image:UnicodeString,base_priority:i32,
    pid:usize,parent:usize,handles:u32,session:u32,reserved3:usize,
    peak_virtual:usize,virtual_size:usize,reserved4:u32,peak_working:usize,
    working:usize,reserved5:usize,quota_paged:usize,reserved6:usize,
    quota_nonpaged:usize,pagefile:usize,peak_pagefile:usize,private_pages:usize,reserved7:[i64;6],
}
#[repr(C)]struct ThreadInformation{
    reserved1:[i64;3],reserved2:u32,start:usize,client_pid:usize,client_tid:usize,
    priority:i32,base_priority:i32,reserved3:u32,state:u32,wait_reason:u32,
}
const HEADER:usize=std::mem::size_of::<ProcessInformation>();
const THREAD:usize=std::mem::size_of::<ThreadInformation>();
const IMAGE:usize=std::mem::offset_of!(ProcessInformation,image);
const PID:usize=std::mem::offset_of!(ProcessInformation,pid);
const _:()={assert!(HEADER==256);assert!(THREAD==80);assert!(IMAGE==56);assert!(PID==80);};
fn u16_at(raw:&[u8],at:usize)->Result<u16>{Ok(u16::from_le_bytes(raw.get(at..at.checked_add(2).ok_or(Invalid::Length)?).ok_or(Invalid::Length)?.try_into().map_err(|_|Invalid::Length)?))}
fn u32_at(raw:&[u8],at:usize)->Result<u32>{Ok(u32::from_le_bytes(raw.get(at..at.checked_add(4).ok_or(Invalid::Length)?).ok_or(Invalid::Length)?.try_into().map_err(|_|Invalid::Length)?))}
fn usize_at(raw:&[u8],at:usize)->Result<usize>{Ok(usize::from_le_bytes(raw.get(at..at.checked_add(8).ok_or(Invalid::Length)?).ok_or(Invalid::Length)?.try_into().map_err(|_|Invalid::Length)?))}
fn parse(raw:&[u8],base:usize,own_pid:u32)->Result<Vec<(u32,String)>>{
        #[cfg(all(test,windows))]
        let _cost_r4=crate::bossrealm::cost_r3::span("r4.process.native.parse-full-buffer");

    if raw.is_empty()||raw.len()>MAXIMUM||own_pid==0||base.checked_add(raw.len()).is_none(){return Err(Invalid::Length);}
    let mut at=0usize;let mut result=Vec::new();let mut pids=BTreeSet::new();
    loop{
        if at%8!=0||raw.len().saturating_sub(at)<HEADER||result.len()>=100000{return Err(Invalid::Records);}
        let next=u32_at(raw,at)?as usize;
        let end=if next==0{raw.len()}else{
            if next%8!=0||next<HEADER{return Err(Invalid::Records);}
            let end=at.checked_add(next).filter(|end|*end<raw.len()).ok_or(Invalid::Records)?;
            if raw.len()-end<HEADER{return Err(Invalid::Records);}end
        };
        let threads=u32_at(raw,at+4)?as usize;
        let fixed=HEADER.checked_add(threads.checked_mul(THREAD).ok_or(Invalid::Records)?).ok_or(Invalid::Records)?;
        if fixed>end-at{return Err(Invalid::Records);}
        let pid=u32::try_from(usize_at(raw,at+PID)?).map_err(|_|Invalid::Records)?;
        if !pids.insert(pid){return Err(Invalid::Records);}
        let length=usize::from(u16_at(raw,at+IMAGE)?);let maximum=usize::from(u16_at(raw,at+IMAGE+2)?);
        let pointer=usize_at(raw,at+IMAGE+8)?;
        if length%2!=0||maximum%2!=0||length>maximum||length/2>=260{return Err(Invalid::Name);}
        let name=if length==0{
            // Only the kernel's idle process can be unnamed. Every other
            // missing/ambiguous name refuses this reader and triggers ToolHelp.
            if pid!=0||maximum!=0||pointer!=0{return Err(Invalid::Name);}String::new()
        }else{
            if pointer%2!=0{return Err(Invalid::Name);}
            let from=pointer.checked_sub(base).ok_or(Invalid::Name)?;
            let until=from.checked_add(maximum).filter(|until|*until<=end).ok_or(Invalid::Name)?;
            if from<at.checked_add(fixed).ok_or(Invalid::Name)?||until<from{return Err(Invalid::Name);}
            let bytes=raw.get(from..from.checked_add(length).ok_or(Invalid::Name)?).ok_or(Invalid::Name)?;
            let wide=bytes.chunks_exact(2).map(|unit|u16::from_le_bytes([unit[0],unit[1]])).collect::<Vec<_>>();
            if wide.contains(&0)||wide.contains(&(b'\\' as u16))||wide.contains(&(b'/' as u16)){return Err(Invalid::Name);}
            // Same lossy UTF16 conversion as original PROCESSENTRY32W names.
            String::from_utf16_lossy(&wide)
        };
        result.push((pid,name));if next==0{break;}at=end;
    }
    if result.len()<2||!pids.contains(&0)||!pids.contains(&own_pid){return Err(Invalid::Records);}Ok(result)
}
fn collect(mut query:impl FnMut(&mut [u8])->(i32,u32),own_pid:u32)->Result<Vec<(u32,String)>>{
        #[cfg(all(test,windows))]
        let _cost_r4=crate::bossrealm::cost_r3::span("r4.process.native.collect.inclusive");

    let mut capacity=INITIAL;
    for _ in 0..RETRIES{
        // u64 backing storage gives the native output its required alignment.
        let count=capacity.checked_add(7).ok_or(Invalid::Length)?/8;
        
        #[cfg(all(test,windows))]
        let cost_r4_6=crate::bossrealm::cost_r3::span("r4.process.native.allocate-and-zero");
let mut aligned=Vec::<u64>::new();aligned.try_reserve_exact(count).map_err(|_|Invalid::Allocation)?;aligned.resize(count,0);
        #[cfg(all(test,windows))]
        drop(cost_r4_6);

        let bytes=unsafe{std::slice::from_raw_parts_mut(aligned.as_mut_ptr().cast::<u8>(),capacity)};
        
        #[cfg(all(test,windows))]
        let cost_r4_7=crate::bossrealm::cost_r3::span("r4.process.native.NtQuerySystemInformation");
let(status,returned)=query(bytes);
        #[cfg(all(test,windows))]
        drop(cost_r4_7);
let returned=returned as usize;
        if status==0{
            if returned<HEADER||returned>capacity{return Err(Invalid::Length);}
            return parse(&bytes[..returned],bytes.as_ptr()as usize,own_pid);
        }
        if !matches!(status,LENGTH_MISMATCH|BUFFER_TOO_SMALL){return Err(Invalid::Status);}
        capacity=capacity.checked_mul(2).ok_or(Invalid::Length)?.max(returned);
        if capacity>MAXIMUM{return Err(Invalid::Length);}
    }Err(Invalid::Length)
}
type NtQuery=unsafe extern "system" fn(i32,*mut c_void,u32,*mut u32)->i32;
#[link(name="kernel32")]
extern "system"{
    fn LoadLibraryExW(name:*const u16,file:*mut c_void,flags:u32)->*mut c_void;
    fn GetProcAddress(module:*mut c_void,name:*const u8)->*mut c_void;
    fn FreeLibrary(module:*mut c_void)->i32;
}
struct Module(*mut c_void);
impl Drop for Module{fn drop(&mut self){unsafe{FreeLibrary(self.0);}}}
fn inventory()->Result<Vec<(u32,String)>>{
        #[cfg(all(test,windows))]
        let _cost_r4=crate::bossrealm::cost_r3::span("r4.process.native.inventory.inclusive");

    let name="ntdll.dll\0".encode_utf16().collect::<Vec<_>>();
    // Trusted System32 search only. Older unsupported loaders fail to the
    // unchanged ToolHelp implementation; never search the working directory.
    
        #[cfg(all(test,windows))]
        let cost_r4_8=crate::bossrealm::cost_r3::span("r4.process.native.system32-load");
let handle=unsafe{LoadLibraryExW(name.as_ptr(),std::ptr::null_mut(),0x800)};
        #[cfg(all(test,windows))]
        drop(cost_r4_8);

    if handle.is_null(){return Err(Invalid::Unavailable);}let module=Module(handle);
    
        #[cfg(all(test,windows))]
        let cost_r4_9=crate::bossrealm::cost_r3::span("r4.process.native.resolve-entry");
let address=unsafe{GetProcAddress(module.0,b"NtQuerySystemInformation\0".as_ptr())};
        #[cfg(all(test,windows))]
        drop(cost_r4_9);

    if address.is_null(){return Err(Invalid::Unavailable);}
    let query:NtQuery=unsafe{std::mem::transmute(address)};
    collect(|bytes|{let mut returned=0u32;let status=unsafe{query(5,bytes.as_mut_ptr().cast(),bytes.len()as u32,&mut returned)};(status,returned)},std::process::id())
}
fn fresh_or_fallback(
    native: impl FnOnce() -> Result<Vec<(u32, String)>>,
    fallback: impl FnOnce() -> std::result::Result<Vec<(u32, String)>, String>,
) -> std::result::Result<Vec<(u32, String)>, String> {
    match native() {
        Ok(rows) => Ok(rows),
        Err(_) => fallback(),
    }
}
pub(super) fn names(
    fallback: impl FnOnce() -> std::result::Result<Vec<(u32, String)>, String>,
) -> std::result::Result<Vec<(u32, String)>, String> {
    fresh_or_fallback(inventory, fallback)
}
#[cfg(test)]#[path="legacy_process_native_tests.rs"]mod tests;
