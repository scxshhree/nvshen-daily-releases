//! One synchronous verification of the original five siblings, never a cache.
use super::*;
use std::collections::BTreeMap;
#[cfg(all(test, windows))]
fn cost223(label: &'static str) -> impl Sized {
    (crate::transport::arena235::cost235_test(label), crate::transport::guildboss::cost_test(label))
}

// Only recheck_recruit_configs223 constructs this inside the full original
// Directory bracket. It cannot be cloned, stored by callers or used to send.
pub(in crate::settings) struct RecruitConfigLeaf223<'a> {
    directory:&'a Directory,
    name:&'a str,
}
fn leaf_metadata223(path:&Path)->Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata)=>{
            let mut redirected=metadata.file_type().is_symlink();
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                redirected|=metadata.file_attributes()&0x400!=0;
            }
            if redirected {return Err(invalid());}
            Ok(Some(metadata))
        },
        Err(error) if error.kind()==std::io::ErrorKind::NotFound=>Ok(None),
        Err(_)=>Err(invalid()),
    }
}
impl RecruitConfigLeaf223<'_> {
    pub(in crate::settings) fn path223(&self)->PathBuf {self.directory.path().join(self.name)}
    fn source223(&self,path:&Path)->Result<()> {
        if path!=self.path223() || path.parent()!=Some(self.directory.path()) {return Err(invalid());}
        let metadata=leaf_metadata223(path)?.ok_or_else(invalid)?;
        if !metadata.is_file() {return Err(invalid());}
        Ok(())
    }
    fn absent223(&self)->Result<()> {
        if leaf_metadata223(&self.path223())?.is_some() {return Err(invalid());}
        Ok(())
    }
    pub(in crate::settings) fn publication223(&self,marker:&Path)->Result<()> {
        let expected=self.directory.path().join(format!("{}{}",self.name,super::super::publication::SUFFIX));
        if marker!=expected || marker.parent()!=Some(self.directory.path()) {return Err(invalid());}
        if leaf_metadata223(marker)?.is_some() {return Err(invalid());}
        Ok(())
    }
}

pub(in crate::settings) fn recheck_recruit_configs223(directory:&Directory,
    configs:&BTreeMap<String,Option<SourceFile>>)->Result<()> {
    recheck_configs_with_source_error223(directory,configs,super::super::recruit::invalid)
}
// Only physical-source errors use the caller's mapper. Unresolved publication
// errors propagate from the same per-config prefix without being remapped.
pub(in crate::settings) fn recheck_configs_with_source_error223(directory:&Directory,
    configs:&BTreeMap<String,Option<SourceFile>>,source_error:fn()->String)->Result<()> {
    #[cfg(all(test, windows))]
    let _deep_cost = cost223("settings.five-configs.total");
    if !directory.path().is_absolute() || configs.len()!=CONFIGS.len()
        || CONFIGS.iter().any(|name|!configs.contains_key(*name)) {
        return Err(source_error());
    }
    #[cfg(all(test, windows))]
    let deep_five_parent_before = cost223("settings.five-configs.parent-before");
    directory.recheck().map_err(|_|source_error())?;
    #[cfg(all(test, windows))]
    drop(deep_five_parent_before);
    let checked=(|| {
        // Preserve the original BTreeMap order and per-name publication prefix.
        for (index,(name,file)) in configs.iter().enumerate() {
            let leaf=RecruitConfigLeaf223 {directory,name};
            super::super::publication::check_recruit_config223(&leaf)?;
            if let Some(file)=file {
                if file.0.path!=leaf.path223() {return Err(source_error());}
                file.recheck_path223(|path|leaf.source223(path)).map_err(|_|source_error())?;
            } else {leaf.absent223().map_err(|_|source_error())?;}
            #[cfg(test)]
            after_config223(index,name);
            #[cfg(not(test))]
            let _=index;
        }
        Ok(())
    })();
    #[cfg(all(test, windows))]
    let deep_five_parent_after = cost223("settings.five-configs.parent-after");
    let parent_after=directory.recheck().map_err(|_|source_error());
    #[cfg(all(test, windows))]
    drop(deep_five_parent_after);
    checked?;
    parent_after
}

#[cfg(test)]
thread_local! {
    static MIDSET223:std::cell::RefCell<Option<Box<dyn FnMut(usize,&str)>>> =
        const {std::cell::RefCell::new(None)};
}
#[cfg(test)]
fn after_config223(index:usize,name:&str) {
    MIDSET223.with(|slot| {
        if let Some(callback)=slot.borrow_mut().as_mut() {callback(index,name);}
    });
}
#[cfg(test)]
pub(in crate::settings) fn install_midset223(callback:Box<dyn FnMut(usize,&str)>) {
    MIDSET223.with(|slot|assert!(slot.borrow_mut().replace(callback).is_none()));
}
#[cfg(test)]
pub(in crate::settings) fn clear_midset223() {MIDSET223.with(|slot|{slot.borrow_mut().take();});}

// The arena ledger and its three SQLite sidecars are fixed siblings of the
// already captured source directory. Verify every leaf inside the same full
// physical Directory bracket used for the original five configuration files.
pub(in crate::settings) fn recheck_arena_wins235(directory:&Directory,path:&Path,file:Option<&SourceFile>)->Result<()> {
    const BASE:&str="arena_daily_wins.sqlite3";
    const SIDES:[&str;3]=["arena_daily_wins.sqlite3-wal","arena_daily_wins.sqlite3-shm","arena_daily_wins.sqlite3-journal"];
    if !directory.path().is_absolute() || path!=directory.path().join(BASE)
        ||file.is_some_and(|file|file.0.path!=path) {return Err(invalid());}
    directory.recheck()?;
    let checked:Result<()>=(|| {
        for (index,name) in SIDES.iter().enumerate() {
            RecruitConfigLeaf223 {directory,name}.absent223()?;
            #[cfg(test)] after_config223(CONFIGS.len()+index,name);
            #[cfg(not(test))] let _=index;
        }
        let leaf=RecruitConfigLeaf223 {directory,name:BASE};
        if let Some(file)=file {file.recheck_path223(|path|leaf.source223(path))?;}else{leaf.absent223()?;}
        #[cfg(test)] after_config223(CONFIGS.len()+SIDES.len(),BASE);
        for (index,name) in SIDES.iter().enumerate() {
            RecruitConfigLeaf223 {directory,name}.absent223()?;
            #[cfg(test)] after_config223(CONFIGS.len()+SIDES.len()+1+index,name);
            #[cfg(not(test))] let _=index;
        }
        Ok(())
    })();
    let after=directory.recheck();
    checked?;after
}

// This retained file belongs to one already captured account parent. The full
// original parent endpoints bracket its complete ID/mtime/byte comparison.
pub(in crate::settings) fn recheck_account_source235(directory:&Directory,file:&SourceFile)->Result<()> {
    if !directory.path().is_absolute()||file.0.path.parent()!=Some(directory.path()) {return Err(invalid());}
    directory.recheck()?;
    let checked=file.recheck_path223(|path| {
        if path!=file.0.path||path.parent()!=Some(directory.path()) {return Err(invalid());}
        let metadata=leaf_metadata223(path)?.ok_or_else(invalid)?;
        if !metadata.is_file() {return Err(invalid());}Ok(())
    });
    #[cfg(test)] after_config223(CONFIGS.len()+7,"account-source");
    let after=directory.recheck();checked?;after
}

// Two complete reads of the original protected file, retaining the original
// source work and second publication marker between full physical parent ends.
pub(in crate::settings) fn recheck_protected_pair235(directory:&Directory,path:&Path,file:Option<&SourceFile>,
    source_error:fn()->String,between:impl FnOnce()->Result<()>)->Result<()> {
    #[cfg(all(test, windows))]
    let _deep_cost = cost223("settings.protected.total");
    if !directory.path().is_absolute()||path.parent()!=Some(directory.path())
        ||file.is_some_and(|file|file.0.path!=path) {return Err(source_error());}
    #[cfg(all(test, windows))]
    let deep_parent_before = cost223("settings.protected.parent-before");
    directory.recheck().map_err(|_|source_error())?;
    #[cfg(all(test, windows))]
    drop(deep_parent_before);
    let leaf=||->Result<()> {
        if let Some(file)=file {
            file.recheck_path223(|current| {
                if current!=path||current.parent()!=Some(directory.path()) {return Err(invalid());}
                let metadata=leaf_metadata223(current)?.ok_or_else(invalid)?;
                if !metadata.is_file() {return Err(invalid());}Ok(())
            }).map_err(|_|source_error())
        }else{
            if leaf_metadata223(path).map_err(|_|source_error())?.is_some() {return Err(source_error());}Ok(())
        }
    };
    let checked:Result<()>=(|| {
        #[cfg(all(test, windows))]
        let deep_read1 = cost223("settings.protected.read1");
        leaf()?;
        #[cfg(all(test, windows))]
        drop(deep_read1);
        #[cfg(all(test, windows))]
        let deep_between = cost223("settings.protected.between");
        between()?;
        #[cfg(all(test, windows))]
        drop(deep_between);
        #[cfg(all(test, windows))]
        let deep_read2 = cost223("settings.protected.read2");
        leaf()?;
        #[cfg(all(test, windows))]
        drop(deep_read2);
        #[cfg(all(test, windows))]
        let deep_publication2 = cost223("settings.protected.publication2");
        if let Some(name)=path.file_name().and_then(|name|name.to_str()) {
            // The same full captured-parent endpoints already enclose this
            // original second marker check; retain marker shape and presence.
            let marker_leaf=RecruitConfigLeaf223 {directory,name};
            super::super::publication::check_recruit_config223(&marker_leaf)?;
        }else{super::super::publication::check_clear(path)?;}
        #[cfg(all(test, windows))]
        drop(deep_publication2);
        #[cfg(test)] after_config223(CONFIGS.len()+8,"protected-pair-end");
        Ok(())})();
    #[cfg(all(test, windows))]
    let deep_parent_after = cost223("settings.protected.parent-after");
    let after=directory.recheck().map_err(|_|source_error());
    #[cfg(all(test, windows))]
    drop(deep_parent_after);
    checked?;after
}
