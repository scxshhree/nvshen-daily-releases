//! Child of strict stonedun import owner. No JSON/input can construct CreatedLeaf.
use super::*;
use crate::settings::source_files::CreatedLeaf;
use std::sync::Arc;

const LIMIT:u64=4*1024*1024;
fn blocked()->String {"来源锁初始化尚未确认或来源已变化，原证据保留".into()}

#[cfg(all(test,windows))]
thread_local! {static STAGE:std::cell::RefCell<Option<Box<dyn FnMut(&str)->Result<()>>>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_stage(hook:Option<Box<dyn FnMut(&str)->Result<()>>>) {STAGE.with(|slot|*slot.borrow_mut()=hook);}
fn stage(name:&str)->Result<()> {
    #[cfg(all(test,windows))]
    {return STAGE.with(|slot|slot.borrow_mut().as_mut().map_or(Ok(()),|hook|hook(name)));}
    #[cfg(not(all(test,windows)))]
    {let _=name;Ok(())}
}

/// Private companion to this SAME Store publication. A legitimate user save
/// carries creation provenance to the actual staged protected file's ID; an
/// arbitrary equal-byte replacement cannot make this owner.
pub(in crate::settings) struct SettingsTransition {
    store:Store, previous:Initialized, next_revision:String,
    staged:SourceFile, record:CreatedLeaf, pending:CreatedLeaf,
}
impl SettingsTransition {
    pub(in crate::settings) fn current(&self)->Result<()> {
        self.pending.current()?;self.previous.with_owned_pending_current()?;
        self.staged.recheck()?;self.record.current()?;self.pending.current()
    }
    pub(in crate::settings) fn release_stage_for_publication(self)->Result<ReadySettingsTransition> {
        self.current()?;
        let Self {store,previous,next_revision,staged,record,pending}=self;
        let staged_mark=staged.mark().clone();
        // Release only this newly-created stage reader before ReplaceFileW.
        // The original protected/source/record/pending owners remain retained.
        drop(staged);
        Ok(ReadySettingsTransition {store,previous,next_revision,staged_mark,record,pending})
    }
}
pub(in crate::settings) struct ReadySettingsTransition {
    store:Store, previous:Initialized, next_revision:String,
    staged_mark:FileMark, record:CreatedLeaf, pending:CreatedLeaf,
}
impl ReadySettingsTransition {
    pub(in crate::settings) fn finish(self)->Result<()> {
        stage("settings-after-publication")?;
        self.pending.current()?;self.record.current()?;
        let actual=SourceFile::capture(&self.store.path,MAX_BYTES as u64)?.ok_or_else(blocked)?;
        if actual.mark()!=&self.staged_mark||digest(actual.raw())!=self.next_revision {return Err(blocked());}
        let held=&self.previous.0;
        held.paths.parent.recheck()?;held.directory.recheck()?;held.lock.recheck()?;
        for(name,file)in &held.configs {files::recheck_file(&held.directory.path().join(name),file.as_ref())?;}
        match &held.state {Some(state)=>state.recheck()?,None=>absent(&held.directory.path().join("unattended.json"))?}
        held.directory.recheck()?;self.record.current()?;self.pending.current()?;
        let Self {store,next_revision,pending,record,..}=self;
        drop(record);pending.remove_owned()?;
        capture(&store,Some(&next_revision))?.ok_or_else(blocked)?.current()
    }
}

pub(in crate::settings) fn prepare_settings_transition(store:&Store,expected:Option<&str>,next:&Document,staged_path:&Path)->Result<Option<SettingsTransition>> {
    let Some(previous)=capture(store,expected)? else{return Ok(None);};
    previous.current()?;
    // Explicit import has its own PreviousCapture and all original native
    // pending guards. A different import proof never inherits this history.
    if next.stonedun_import.as_ref()!=Some(previous.proof())||next.legacy_source.as_deref()!=Some(previous.source()) {return Ok(None);}
    let staged=SourceFile::capture(staged_path,MAX_BYTES as u64)?.ok_or_else(blocked)?;
    let next_revision=digest(staged.raw());let next_paths=paths(store,previous.proof(),&next_revision)?;
    if std::path::absolute(staged_path).map_err(|_|blocked())?.parent()!=std::path::absolute(&store.path).map_err(|_|blocked())?.parent()
        || next_paths.pending!=previous.0.paths.pending {return Err(blocked());}
    absent(&next_paths.completed)?;absent(&next_paths.pending)?;
    stage("settings-before-intent")?;previous.current()?;staged.recheck()?;
    let intent=credentials::protect(&serde_json::to_vec(&json!({"schema":1,"phase":"settings-publication","previous":expected,"next":next_revision})).map_err(|_|blocked())?).map_err(|_|blocked())?;
    let pending=CreatedLeaf::create(&next_paths.parent,&next_paths.pending,intent.as_bytes(),LIMIT)?;
    previous.with_owned_pending_current()?;staged.recheck()?;pending.current()?;
    let record=CreatedLeaf::create(&next_paths.parent,&next_paths.completed,b"",LIMIT)?;
    let mut completed=previous.0.completed.clone();completed.id=uuid::Uuid::new_v4();
    completed.origin_revision=next_revision.clone();completed.origin_protected=staged.mark().clone();
    completed.record_identity=record.identity();completed.record_modified_nanos=record.modified_nanos();
    let encoded=credentials::protect(&serde_json::to_vec(&completed).map_err(|_|blocked())?).map_err(|_|blocked())?;
    let record=record.fill_owned(encoded.as_bytes(),LIMIT)?;
    let transition=SettingsTransition {store:store.clone(),previous,next_revision,staged,record,pending};
    transition.current()?;stage("settings-after-record")?;Ok(Some(transition))
}

#[derive(Clone,Serialize,Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct Completed {
    schema:u8,
    id:uuid::Uuid,
    settings_path:PathBuf,
    settings_parent:FileId,
    origin_revision:String,
    origin_protected:FileMark,
    request_digest:String,
    record_identity:FileId,
    record_modified_nanos:String,
    imported:ImportProof,
    created_lock:FileMark,
}

struct Paths { parent:Directory, completed:PathBuf, pending:PathBuf }
fn paths(store:&Store,proof:&ImportProof,revision:&str)->Result<Paths> {
    let protected=std::path::absolute(&store.path).map_err(|_|blocked())?;
    let parent=Directory::capture(protected.parent().ok_or_else(blocked)?)?;
    let name=protected.file_name().and_then(|v|v.to_str()).ok_or_else(blocked)?;
    if name.len()>140 {return Err(blocked());}
    let key=proof.original_provenance_sha256(&proof.source)?;
    let completed_key=digest(&serde_json::to_vec(&("created-source-lock-settings-owner-v1",&key,revision)).map_err(|_|blocked())?);
    Ok(Paths {completed:parent.path().join(format!("{name}.source-lock-{completed_key}.protected")),
        pending:parent.path().join(format!("{name}.source-lock-{key}.pending")),parent})
}

#[derive(Clone)]
pub(in crate::settings) struct Initialized(Arc<InitializedHeld>);
struct InitializedHeld {
    paths:Paths,
    protected:SourceFile,
    directory:Directory,
    configs:BTreeMap<String,Option<SourceFile>>,
    state:Option<FenceFile>,
    lock:SourceFile,
    record:SourceFile,
    completed:Completed,
}
impl Initialized {
    pub(in crate::settings) fn current(&self)->Result<()> {
        absent(&self.0.paths.pending)?;self.with_owned_pending_current()?;absent(&self.0.paths.pending)
    }
    fn with_owned_pending_current(&self)->Result<()> {
        let held=&self.0;
        held.paths.parent.recheck()?;
        held.record.recheck()?; held.protected.recheck()?;
        held.directory.recheck()?;
        for(name,file)in &held.configs {files::recheck_file(&held.directory.path().join(name),file.as_ref())?;}
        match &held.state {Some(state)=>state.recheck()?,None=>absent(&held.directory.path().join("unattended.json"))?}
        held.lock.recheck()?;
        if held.lock.mark()!=&held.completed.created_lock {return Err(blocked());}
        held.directory.recheck()?; held.protected.recheck()?; held.record.recheck()?;
        held.paths.parent.recheck()
    }
    pub(in crate::settings) fn current_for_replacement(&self,namespace:&crate::settings::source_files::ReplacementNamespace)->Result<()> {
        absent(&self.0.paths.pending)?;
        let held=&self.0;
        held.paths.parent.recheck()?;
        held.record.recheck()?; held.protected.recheck()?;
        held.directory.recheck()?;
        for(name,file)in &held.configs {files::recheck_file(&held.directory.path().join(name),file.as_ref())?;}
        match &held.state {Some(state)=>state.recheck()?,None=>absent(&held.directory.path().join("unattended.json"))?}
        namespace.current_for_mark(held.directory.path(),held.lock.mark())?;
        if held.lock.mark()!=&held.completed.created_lock {return Err(blocked());}
        held.directory.recheck()?; held.protected.recheck()?; held.record.recheck()?;
        held.paths.parent.recheck()?;
        absent(&held.paths.pending)
    }
    fn caretaker_mark(&self)->CaretakerMark {
        CaretakerMark {state_file:self.0.completed.imported.caretaker.as_ref().expect("checked original caretaker").state_file.clone(),
            lock_file:Presence::Present {mark:self.0.completed.created_lock.clone()},clear_at_import:true}
    }
    pub(in crate::settings) fn source(&self)->&Path {self.0.directory.path()}
    fn proof(&self)->&ImportProof {&self.0.completed.imported}
}

fn config_capture(document:&Document,directory:&Directory)->Result<BTreeMap<String,Option<SourceFile>>> {
    let mut configs=BTreeMap::new(); let mut any=false;
    for name in CONFIGS {
        let file=SourceFile::capture(&directory.path().join(name),MAX_BYTES as u64)?;
        any|=file.is_some();configs.insert(name.into(),file);
    }
    if !any {return Err(blocked());}
    files::verify_source_configs(document,directory,&configs).map_err(|_|blocked())?;
    Ok(configs)
}

/// Loading unrelated readonly tasks checks any managed intent/completion but
/// does not turn an unmanaged later source leaf into a creation certificate.
/// The strict capture/needs/bind paths below remain unchanged for actual work.
pub(in crate::settings) fn check_record_for_loading(store:&Store,expected:Option<&str>)->Result<()> {
    publication::check_clear(&store.path)?;
    let protected=SourceFile::capture(&store.path,MAX_BYTES as u64)?;
    if protected.as_ref().map(|file|digest(file.raw())).as_deref()!=expected {return Err(blocked());}
    let document=decode(protected.as_ref().map(SourceFile::raw))?;
    let Some(proof)=document.stonedun_import.as_ref() else{return Ok(());};proof.validate_shape()?;
    if !proof.has_caretaker_provenance() {return Ok(());}
    let paths=paths(store,proof,expected.ok_or_else(blocked)?)?;absent(&paths.pending)?;
    if SourceFile::capture(&paths.completed,LIMIT)?.is_some() {
        capture(store,expected)?.ok_or_else(blocked)?.current()?;
    }
    absent(&paths.pending)
}

/// Read-only: no missing source, metadata, lock, SQLite or directory is created.
pub(in crate::settings) fn capture(store:&Store,expected:Option<&str>)->Result<Option<Initialized>> {
    publication::check_clear(&store.path)?;
    let protected=SourceFile::capture(&store.path,MAX_BYTES as u64)?;
    if protected.as_ref().map(|file|digest(file.raw())).as_deref()!=expected {return Err(blocked());}
    let document=decode(protected.as_ref().map(SourceFile::raw))?;
    capture_document(store,expected,protected,&document)
}

fn capture_document(store:&Store,expected:Option<&str>,protected:Option<SourceFile>,document:&Document)->Result<Option<Initialized>> {
    let Some(proof)=document.stonedun_import.as_ref() else {return Ok(None);};
    proof.validate_shape()?;
    if !proof.has_caretaker_provenance() {return Ok(None);}
    let protected=protected.ok_or_else(blocked)?;
    let paths=paths(store,proof,expected.ok_or_else(blocked)?)?; absent(&paths.pending)?;
    let Some(record)=SourceFile::capture(&paths.completed,LIMIT)? else {
        // A late leaf or a copied/replaced protected owner has no completed
        // record for this exact revision. Original Absent cannot become Present.
        if matches!(proof.caretaker.as_ref().map(|value|&value.lock_file),Some(Presence::Absent)) {absent(&proof.source.join("unattended.lock"))?;}
        return Ok(None);
    };
    let raw=std::str::from_utf8(record.raw()).map_err(|_|blocked())?;
    let plain=credentials::unprotect(raw).map_err(|_|blocked())?;
    let completed:Completed=serde_json::from_slice(&plain).map_err(|_|blocked())?;
    let original=proof.caretaker.as_ref().ok_or_else(blocked)?;
    // A completed creation is source provenance, not fresh task parameters.
    // An explicit Store save can mint a new owner record from its actual staged
    // FileID under the same pending fence; an arbitrary replacement cannot.
    if completed.schema!=1 || completed.id.get_version_num()!=4 || completed.settings_path!=std::path::absolute(&store.path).map_err(|_|blocked())?
        || record.mark().physical_id()!=&completed.record_identity || record.mark().modified_nanos_text()!=completed.record_modified_nanos
        || completed.settings_parent!=*paths.parent.id() || completed.imported!=*proof
        || completed.origin_revision!=completed.origin_protected.hash() || !completed.origin_protected.bounded(MAX_BYTES as u64)
        || completed.origin_revision!=expected.ok_or_else(blocked)? || completed.origin_protected!=*protected.mark()
        || completed.request_digest.len()!=64 || !completed.request_digest.bytes().all(|v|v.is_ascii_digit()||(b'a'..=b'f').contains(&v))
        || !original.clear_at_import || !matches!(original.lock_file,Presence::Absent)
        || !completed.created_lock.bounded(MAX_CARETAKER_LOCK) || completed.created_lock.bytes()!=0
        || document.legacy_source.as_deref()!=Some(proof.source.as_path()) {return Err(blocked());}
    let directory=Directory::capture(&proof.source)?;
    let configs=config_capture(&document,&directory)?;
    if directory.id()!=&proof.source_id || configs.iter().any(|(name,file)|proof.configs.get(name)!=Some(&file.as_ref().map(|file|file.mark().clone()))) {return Err(blocked());}
    let state=FenceFile::capture(&proof.source.join("unattended.json"),MAX_CARETAKER)?;
    let state_mark=state.as_ref().map_or(Presence::Absent,|file|Presence::Present {mark:file.mark().clone()});
    if state_mark!=original.state_file {return Err(blocked());}
    let lock=SourceFile::capture(&proof.source.join("unattended.lock"),MAX_CARETAKER_LOCK)?.ok_or_else(blocked)?;
    if lock.mark()!=&completed.created_lock {return Err(blocked());}
    let value=Initialized(Arc::new(InitializedHeld {paths,protected,directory,configs,state,lock,record,completed}));
    value.current()?; Ok(Some(value))
}

// No cache of CURRENT source, receipt rows, lock state or completion files.
// Original owns this exact decrypted document from capture_at_load. Its held
// protected file is reread by physical ID/raw bytes around every invocation.
fn capture_retained(original:&Original)->Result<Option<Initialized>> {
    original.check_result_custody()?;
    let held=&original.0;
    if std::path::absolute(&held.store.path).map_err(|_|blocked())?!=held.protected_path{return Err(blocked());}
    publication::check_clear(&held.protected_path)?;held.protected.recheck()?;
    let result=capture_document(&held.store,Some(original.revision()),Some(held.protected.clone()),&held.document)?;
    held.protected.recheck()?;publication::check_clear(&held.protected_path)?;
    Ok(result)
}

pub(in crate::settings) fn validate_original_source(original:&Original)->Result<()> {
    let held=&original.0;let proof=held.import_proof.as_ref().ok_or_else(blocked)?;
    if let Some(initialized)=capture_retained(original)? {
        if initialized.proof()!=proof||initialized.source()!=held.directory.path()||held.directory.id()!=&proof.source_id
            ||held.configs.iter().any(|(name,file)|proof.configs.get(name)!=Some(&file.as_ref().map(|file|file.mark().clone()))){return Err(blocked());}
        initialized.current()
    } else {proof.validate_source(&held.directory,&held.configs)}
}

pub(in crate::settings) fn check_original_role(original:&Original,rid:u32,server:&str)->Result<bool> {
    let held=&original.0;let proof=held.import_proof.as_ref().ok_or_else(blocked)?;
    if let Some(initialized)=capture_retained(original)? {
        if initialized.proof()!=proof||initialized.source()!=original.source(){return Err(blocked());}
        initialized.current()?;let mut projected=proof.clone();projected.caretaker=Some(initialized.caretaker_mark());
        projected.check_role(original.source(),rid,server)
    } else {proof.check_role(original.source(),rid,server)}
}

pub(in crate::settings) fn validate_source(store:&Store,expected:Option<&str>,proof:&ImportProof,directory:&Directory,configs:&BTreeMap<String,Option<SourceFile>>)->Result<()> {
    if let Some(initialized)=capture(store,expected)? {
        if initialized.proof()!=proof || initialized.source()!=directory.path() || directory.id()!=&proof.source_id
            || configs.iter().any(|(name,file)|proof.configs.get(name)!=Some(&file.as_ref().map(|file|file.mark().clone()))) {return Err(blocked());}
        initialized.current()
    } else { proof.validate_source(directory,configs) }
}

pub(in crate::settings) fn initialize(store:&Store,expected:Option<&str>,request:&crate::economic_callers::source_initialization::Request)->Result<Option<Initialized>> {
    request.current()?;
    let raw=read(&store.path)?.ok_or_else(blocked)?;
    if expected!=Some(digest(&raw).as_str()) {return Err(blocked());}
    let document=decode(Some(&raw))?;
    let Some(proof)=document.stonedun_import.as_ref() else {return Err(blocked());};
    proof.validate_shape()?;
    let original=proof.caretaker.as_ref().ok_or_else(blocked)?;
    let directory=Directory::capture(document.legacy_source.as_deref().ok_or_else(blocked)?)?;
    let configs=config_capture(&document,&directory)?;
    if let Some(value)=capture(store,expected)? {value.current()?;request.current()?;return Ok(Some(value));}
    proof.validate_source(&directory,&configs)?;
    if matches!(original.lock_file,Presence::Present {..}) {return Ok(None);}
    // Only creating a formerly absent lock needs the global import-clear
    // diagnostic. Reusing the exact original Present source does not clear
    // another role's pending work; each task still acquires its own Guard.
    if !original.clear_at_import {return Err(blocked());}
    let paths=paths(store,proof,expected.ok_or_else(blocked)?)?; absent(&paths.pending)?; absent(&paths.completed)?;
    let protected=SourceFile::capture(&store.path,MAX_BYTES as u64)?.ok_or_else(blocked)?;
    if digest(protected.raw())!=digest(&raw) {return Err(blocked());}
    request.current()?; proof.validate_source(&directory,&configs)?;
    let id=uuid::Uuid::new_v4();
    stage("before-intent")?; request.current()?;proof.validate_source(&directory,&configs)?;
    let intent=credentials::protect(&serde_json::to_vec(&json!({"schema":1,"id":id,"originRevision":digest(&raw),"source":proof.source,"phase":"creating"})).map_err(|_|blocked())?).map_err(|_|blocked())?;
    let pending=CreatedLeaf::create(&paths.parent,&paths.pending,intent.as_bytes(),LIMIT)?;
    stage("before-create")?;
    request.current()?; protected.recheck()?; directory.recheck()?;
    proof.validate_source(&directory,&configs)?;
    let created=CreatedLeaf::create(&directory,&directory.path().join("unattended.lock"),b"",MAX_CARETAKER_LOCK)?;
    stage("after-create")?;
    created.current()?; request.current()?; protected.recheck()?; directory.recheck()?;
    for(name,file)in &configs {files::recheck_file(&directory.path().join(name),file.as_ref())?;}
    let current=CaretakerCapture::capture(directory.path())?;
    let expected_mark=CaretakerMark {lock_file:Presence::Present {mark:created.mark().clone()},..original.clone()};
    if current.mark()!=expected_mark {return Err(blocked());}
    stage("before-record")?; request.current()?;protected.recheck()?;current.recheck()?;created.current()?;
    let record=CreatedLeaf::create(&paths.parent,&paths.completed,b"",LIMIT)?;
    let completed=Completed {schema:1,id,settings_path:std::path::absolute(&store.path).map_err(|_|blocked())?,settings_parent:paths.parent.id().clone(),
        origin_revision:digest(&raw),origin_protected:protected.mark().clone(),request_digest:request.binding_digest()?,
        record_identity:record.identity(),record_modified_nanos:record.modified_nanos(),imported:proof.clone(),created_lock:created.mark().clone()};
    let encoded=credentials::protect(&serde_json::to_vec(&completed).map_err(|_|blocked())?).map_err(|_|blocked())?;
    let record=record.fill_owned(encoded.as_bytes(),LIMIT)?;
    stage("after-record")?;
    request.current()?; protected.recheck()?; current.recheck()?; created.current()?; record.current()?; paths.parent.recheck()?;
    drop(current); drop(record); drop(created);
    stage("before-dispose")?;request.current()?;protected.recheck()?;
    pending.remove_owned()?;
    let value=capture(store,expected)?.ok_or_else(blocked)?;value.current()?;request.current()?;Ok(Some(value))
}

#[cfg(all(test,windows))]
pub(crate) fn metadata_paths(store:&Store,expected:Option<&str>)->Result<(PathBuf,PathBuf)> {
    let raw=read(&store.path)?.ok_or_else(blocked)?;if Some(digest(&raw)).as_deref()!=expected {return Err(blocked());}
    let document=decode(Some(&raw))?;let proof=document.stonedun_import.as_ref().ok_or_else(blocked)?;
    let paths=paths(store,proof,expected.ok_or_else(blocked)?)?;Ok((paths.completed,paths.pending))
}

pub(in crate::settings) fn needs_initialization(store:&Store,expected:Option<&str>)->Result<bool> {
    if capture(store,expected)?.is_some() {return Ok(false);}
    let raw=read(&store.path)?.ok_or_else(blocked)?;
    if Some(digest(&raw)).as_deref()!=expected {return Err(blocked());}
    let document=decode(Some(&raw))?;
    if document.local_workspace.is_some() {
        store.selected_source(&document)?.ok_or_else(blocked)?;
        return Ok(false);
    }
    let proof=document.stonedun_import.as_ref().ok_or_else(blocked)?;
    proof.validate_shape()?;
    let caretaker=proof.caretaker.as_ref().ok_or_else(blocked)?;
    let directory=Directory::capture(document.legacy_source.as_deref().ok_or_else(blocked)?)?;
    let configs=config_capture(&document,&directory)?;
    proof.validate_source(&directory,&configs)?;
    match &caretaker.lock_file {
        Presence::Present {..}=>Ok(false),
        Presence::Absent if caretaker.clear_at_import=>Ok(true),
        Presence::Absent=>Err(blocked()),
    }
}

/// The original strict function remains unchanged and still refuses ordinary
/// Absent→Present. Only a verified private initialized owner reaches this path.
pub(in crate::settings) fn capture_previous_controlled(store:&Store,expected:Option<&str>)->Result<PreviousCapture> {
    let Some(initialized)=capture(store,expected)? else {return capture_previous(store,expected);};
    initialized.current()?;
    let protected=SourceFile::capture(&store.path,MAX_BYTES as u64)?.ok_or_else(blocked)?;
    if Some(digest(protected.raw())).as_deref()!=expected {return Err(blocked());}
    let proof=initialized.proof(); let directory=Directory::capture(&proof.source)?;
    let receipts=RootCapture::capture(&proof.source.join(ROOT))?;let caretaker=CaretakerCapture::capture(&proof.source)?;
    if directory.id()!=&proof.source_id || receipts.mark()!=proof.receipts || !receipts.all_clear()
        || caretaker.mark()!=initialized.caretaker_mark() || !caretaker.clear_at_import {return Err(blocked());}
    let previous=PreviousCapture {path:store.path.clone(),protected:Some(protected),source:Some(PreviousSource {directory,receipts,caretaker}),controlled:Some(initialized.clone())};
    previous.recheck()?; initialized.current()?; Ok(previous)
}

pub(in crate::settings) fn check_role(store:&Store,expected:Option<&str>,proof:&ImportProof,source:&Path,rid:u32,server:&str)->Result<bool> {
    if let Some(initialized)=capture(store,expected)? {
        if initialized.proof()!=proof || initialized.source()!=source {return Err(blocked());}
        initialized.current()?;
        // Only the caretaker lock is projected. Original receipt namespace,
        // role keys and every receipt byte/ID continue the same strict code.
        let mut projected=proof.clone();projected.caretaker=Some(initialized.caretaker_mark());
        projected.check_role(source,rid,server)
    } else {proof.check_role(source,rid,server)}
}
