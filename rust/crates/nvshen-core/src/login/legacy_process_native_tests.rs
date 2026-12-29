use super::*;
fn put16(raw:&mut[u8],at:usize,value:u16){raw[at..at+2].copy_from_slice(&value.to_le_bytes());}
fn put32(raw:&mut[u8],at:usize,value:u32){raw[at..at+4].copy_from_slice(&value.to_le_bytes());}
fn put64(raw:&mut[u8],at:usize,value:usize){raw[at..at+8].copy_from_slice(&value.to_le_bytes());}
fn fixture(name:&[u16])->Vec<u8>{
    let mut raw=vec![0u8;HEADER*2+(name.len()+1)*2];let base=raw.as_ptr()as usize;
    put32(&mut raw,0,HEADER as u32);put64(&mut raw,HEADER+PID,7);
    put16(&mut raw,HEADER+IMAGE,(name.len()*2)as u16);put16(&mut raw,HEADER+IMAGE+2,((name.len()+1)*2)as u16);
    put64(&mut raw,HEADER+IMAGE+8,base+HEADER*2);
    for(i,value)in name.iter().enumerate(){put16(&mut raw,HEADER*2+i*2,*value);}raw
}
fn check(raw:&[u8])->Result<Vec<(u32,String)>>{parse(raw,raw.as_ptr()as usize,7)}
fn fill_valid(bytes:&mut[u8])->u32{
    let name="女神日常.exe".encode_utf16().collect::<Vec<_>>();let value=fixture(&name);let size=value.len();bytes[..size].copy_from_slice(&value);
    put64(bytes,HEADER+IMAGE+8,bytes.as_ptr()as usize+HEADER*2);size as u32
}
#[test]
fn legacy_process_native_complete_record_chain_retains_original_exact_case_and_unicode_names(){
    let raw=fixture(&"女神日常.exe".encode_utf16().collect::<Vec<_>>());let rows=check(&raw).unwrap();assert_eq!(rows,vec![(0,String::new()),(7,"女神日常.exe".into())]);
    assert!(super::super::is_legacy_name(&rows[1].1));assert!(!super::super::is_legacy_name(&rows[0].1));
}
#[test]
fn legacy_process_native_offsets_cannot_loop_overlap_skip_header_or_leave_buffer(){
    for offset in [1,8,(HEADER-8)as u32,(HEADER+1)as u32,u32::MAX]{let mut raw=fixture(&[b'x' as u16]);put32(&mut raw,0,offset);assert!(check(&raw).is_err(),"{offset}");}
    let mut raw=fixture(&[b'x' as u16]);put32(&mut raw,HEADER,HEADER as u32);assert!(check(&raw).is_err());
}
#[test]
fn legacy_process_native_unicode_length_maximum_pointer_and_record_capacity_are_bounded(){
    for mode in 0..8{let mut raw=fixture(&[b'x' as u16]);let base=raw.as_ptr()as usize;
        match mode{0=>put16(&mut raw,HEADER+IMAGE,1),1=>put16(&mut raw,HEADER+IMAGE+2,1),2=>put16(&mut raw,HEADER+IMAGE,8),
            3=>put64(&mut raw,HEADER+IMAGE+8,base-2),4=>put64(&mut raw,HEADER+IMAGE+8,base+1),
            5=>put64(&mut raw,HEADER+IMAGE+8,base+HEADER),6=>put64(&mut raw,HEADER+IMAGE+8,usize::MAX-1),
            _=>put16(&mut raw,HEADER+IMAGE+2,65534)}assert!(check(&raw).is_err(),"{mode}");}
}
#[test]
fn legacy_process_native_utf16_uses_original_lossy_conversion_and_refuses_ambiguous_file_names(){
    let raw=fixture(&[0xD800,b'x' as u16]);assert_eq!(check(&raw).unwrap()[1].1,String::from_utf16_lossy(&[0xD800,b'x' as u16]));
    for name in [vec![0],vec![b'\\' as u16,b'x' as u16],vec![b'/' as u16,b'x' as u16],vec![b'x' as u16;260]]{
        let raw=fixture(&name);assert!(check(&raw).is_err());}
}
#[test]
fn legacy_process_native_zero_partial_empty_missing_own_and_duplicate_pid_are_refused(){
    for raw in [vec![],vec![0;HEADER-1],vec![0;HEADER]]{assert!(check(&raw).is_err());}
    let mut raw=fixture(&[b'x' as u16]);put64(&mut raw,HEADER+PID,0);assert!(check(&raw).is_err());
    let mut raw=fixture(&[b'x' as u16]);put64(&mut raw,HEADER+PID,9);assert!(check(&raw).is_err());
    let mut raw=fixture(&[b'x' as u16]);put16(&mut raw,HEADER+IMAGE,0);put16(&mut raw,HEADER+IMAGE+2,0);put64(&mut raw,HEADER+IMAGE+8,0);assert!(check(&raw).is_err());
}
#[test]
fn legacy_process_native_thread_tail_count_cannot_overlap_name_or_next_process(){
    for count in [1,u32::MAX]{let mut raw=fixture(&[b'x' as u16]);put32(&mut raw,4,count);assert!(check(&raw).is_err());
        let mut raw=fixture(&[b'x' as u16]);put32(&mut raw,HEADER+4,count);assert!(check(&raw).is_err());}
}
#[test]
fn legacy_process_native_growth_preserves_status_and_returned_length_before_complete_parse(){
    let mut calls=0;let rows=collect(|bytes|{calls+=1;if calls==1{return(LENGTH_MISMATCH,(INITIAL+8)as u32);}assert!(bytes.len()>=INITIAL+8);(0,fill_valid(bytes))},7).unwrap();
    assert_eq!(calls,2);assert_eq!(rows[1].1,"女神日常.exe");
}
#[test]
fn legacy_process_native_truncated_success_warning_and_unknown_error_never_supply_names(){
    for mode in 0..5{let mut calls=0;let result=collect(|bytes|{calls+=1;match mode{0=>(0,0),1=>(0,(bytes.len()+1)as u32),2=>(0x80000005u32 as i32,1),3=>(-1,0),_=>(1,fill_valid(bytes))}},7);assert!(result.is_err(),"{mode}");assert_eq!(calls,1);}
}
#[test]
fn legacy_process_native_growth_cap_retry_limit_and_required_length_overflow_fail_closed(){
    let mut calls=0;assert!(collect(|_|{calls+=1;(LENGTH_MISMATCH,0)},7).is_err());assert_eq!(calls,RETRIES);
    let mut calls=0;assert!(collect(|_|{calls+=1;(BUFFER_TOO_SMALL,u32::MAX)},7).is_err());assert_eq!(calls,1);
}
#[test]
fn legacy_process_native_any_reader_failure_runs_the_original_fresh_toolhelp_fallback_once(){
    use std::cell::Cell;let called=Cell::new(0);
    for failure in [Invalid::Unavailable,Invalid::Status,Invalid::Length,Invalid::Allocation,Invalid::Records,Invalid::Name]{
        let before=called.get();
        let rows=fresh_or_fallback(||Err(failure),||{
            called.set(called.get()+1);
            Ok(vec![(17,"NVSHENDAILY-PYTHON.EXE".into())])
        }).unwrap();
        assert_eq!(called.get(),before+1);
        assert_eq!(rows,[(17,"NVSHENDAILY-PYTHON.EXE".to_owned())]);
        assert!(super::super::has_other_legacy(&rows,7));
        assert!(!super::super::has_other_legacy(&rows,17));
    }
    assert_eq!(fresh_or_fallback(||Err(Invalid::Status),||Err("original ToolHelp unavailable".into())).unwrap_err(),"original ToolHelp unavailable");
}
#[test]
fn legacy_process_native_each_check_invokes_a_new_complete_query_and_has_no_permission_cache(){
    use std::cell::Cell;let queries=Cell::new(0);
    for _ in 0..2{
        let rows=fresh_or_fallback(||{queries.set(queries.get()+1);collect(|bytes|(0,fill_valid(bytes)),7)},||panic!("valid complete buffer must not fallback")).unwrap();
        assert!(!super::super::has_other_legacy(&rows,7));
        assert!(super::super::has_other_legacy(&rows,8));
    }
    assert_eq!(queries.get(),2);
}
#[test]
fn legacy_process_native_real_os_inventory_is_complete_and_contains_own_executable_name(){
    let rows=inventory().expect("real complete NtQuery reader must work; fallback is tested separately");
    let own=rows.iter().find(|(pid,_)|*pid==std::process::id()).unwrap();let executable=std::env::current_exe().unwrap();
    assert!(own.1.eq_ignore_ascii_case(&executable.file_name().unwrap().to_string_lossy()));assert!(rows.iter().any(|(pid,_)|*pid==0));assert!(rows.len()>1);
    let old=super::super::names_toolhelp().unwrap();
    assert!(old.iter().any(|(pid,name)|*pid==own.0&&name.eq_ignore_ascii_case(&own.1)));
    assert_eq!(super::super::has_other_legacy(&rows,own.0),super::super::has_other_legacy(&old,own.0));
}
