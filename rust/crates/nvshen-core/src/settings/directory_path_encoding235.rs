//! Immutable Windows path spelling only. Every physical attribute read stays current.
use super::*;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Storage::FileSystem::{GetFileAttributesW,INVALID_FILE_ATTRIBUTES,FILE_ATTRIBUTE_REPARSE_POINT};

pub(super) struct Names235 {path:PathBuf,ancestors:Vec<Box<[u16]>>}
enum Inspection235 {Clear,Fallback,Redirect}
impl Names235 {
    /// Pure UTF16 spelling, not a source/metadata/permission snapshot.
    pub(super) fn capture(path:&Path)->Option<Self>{
        if !local_disk_ancestry235(path){return None;}
        let mut ancestors=Vec::new();
        for component in path.ancestors(){
            let mut wide=component.as_os_str().encode_wide().collect::<Vec<_>>();
            // If any ancestor has NUL, the first complete leaf already has it.
            // The old loop also falls back before its first native query.
            if wide.contains(&0){return None;}
            wide.push(0);ancestors.push(wide.into_boxed_slice());
        }
        Some(Self{path:path.into(),ancestors})
    }
    fn inspect(&self,mut attributes:impl FnMut(&[u16])->u32)->Inspection235{
        for name in &self.ancestors{
            let current=attributes(name);
            if current==INVALID_FILE_ATTRIBUTES{return Inspection235::Fallback;}
            if current&FILE_ATTRIBUTE_REPARSE_POINT!=0{return Inspection235::Redirect;}
        }
        Inspection235::Clear
    }
    pub(super) fn check(&self,path:&Path)->Result<()>{
        if path.as_os_str()!=self.path.as_os_str(){return directory_path_check235(path);}
        match self.inspect(|name|unsafe{GetFileAttributesW(name.as_ptr())}){
            Inspection235::Clear=>Ok(()),
            Inspection235::Fallback=>path_check(path),
            Inspection235::Redirect=>Err(invalid()),
        }
    }
}

#[cfg(test)]
#[path="directory_path_encoding235_tests.rs"]
mod tests;
