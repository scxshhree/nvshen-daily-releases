//! Protected raw pass options and explicit policy for a future junior activation.
use super::*;
use crate::battlepass::Options;
use source_files::{Directory, SourceFile};
use std::sync::Arc;

pub(super) const WORKSPACE_UNLOCK_CAP: &str = "_workspace_junior_unlock_cap";

pub(super) fn record_workspace_activation(document: &mut Document, patch: &Map<String, Value>) {
    if document.local_workspace.is_none()
        || (!patch.contains_key("unlock_profitable") && !patch.contains_key("max_unlock_cost"))
    {
        return;
    }
    let Some(row) = document.params.get_mut("battlepass").and_then(Value::as_object_mut) else {
        return;
    };
    row.remove(WORKSPACE_UNLOCK_CAP);
    // Only a direct task save of both controls can authorize an activation.
    if patch.get("unlock_profitable") == Some(&Value::Bool(true)) {
        if let Some(cap) = patch.get("max_unlock_cost").and_then(Value::as_u64).filter(|n| *n > 0) {
            row.insert(WORKSPACE_UNLOCK_CAP.into(), json!(cap));
        }
    }
}

pub(super) fn workspace_activation_saved(row: Option<&Map<String, Value>>) -> bool {
    row.is_some_and(|row| {
        row.get("unlock_profitable") == Some(&Value::Bool(true))
            && row.get("max_unlock_cost").and_then(Value::as_u64).is_some_and(|n| n > 0)
            && row.get("max_unlock_cost") == row.get(WORKSPACE_UNLOCK_CAP)
    })
}

struct Workspace {
    directory: Directory,
    lock: SourceFile,
    policy: Option<recruit_policy::Captured>,
}

fn retain_workspace(
    store: &Store,
    document: &Document,
    source: Option<&Path>,
    revision: Option<&str>,
) -> Result<Option<Arc<Workspace>>> {
    if document.local_workspace.is_none() {
        return Ok(None);
    }
    let directory = Directory::capture(source.ok_or_else(origin_error)?)?;
    let lock = local_workspace::retain_task_lock(store, document, Some(&directory))?
        .ok_or_else(origin_error)?;
    let policy = if workspace_activation_saved(document.params.get("battlepass").and_then(Value::as_object)) {
        let path = std::path::absolute(&store.path).map_err(|_| origin_error())?;
        Some(recruit_policy::Captured::capture(document, &path, revision)?)
    } else {
        None
    };
    Ok(Some(Arc::new(Workspace { directory, lock, policy })))
}

#[derive(Clone)]
pub(crate) struct Original {
    store: Store,
    revision: Option<String>,
    source: Option<PathBuf>,
    files: BTreeMap<String, Option<String>>,
    archive: BTreeMap<String, Value>,
    row: Option<Value>,
    options: Options,
    saved_care: Value,
    original_params: Option<Value>,
    original_care: Option<Value>,
    complete_daily_v8:Option<Value>,
    workspace: Option<Arc<Workspace>>,
}

fn origin_error() -> String {
    "Saved battlepass options or original explicit spending policy are unavailable".into()
}

fn explicit_policy(care: &Value, identity: &str) -> Result<crate::spending::Policy> {
    if identity.len() != 64
        || !identity
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(origin_error());
    }
    let root = care.as_object().ok_or_else(origin_error)?;
    let profile = match root.get("roles") {
        Some(roles) => roles.as_object().ok_or_else(origin_error)?.get(identity),
        None => None,
    };
    let selected = profile.unwrap_or(care);
    let value = selected
        .as_object()
        .ok_or_else(origin_error)?
        .get("spending")
        .ok_or_else(origin_error)?;
    let policy: crate::spending::Policy =
        serde_json::from_value(value.clone()).map_err(|_| origin_error())?;
    policy.validate().map_err(|_| origin_error())?;
    Ok(policy)
}

fn option_values(options: &Options) -> Value {
    json!({
        "claim":options.claim,
        "meme_only":options.meme_only,
        "unlock_profitable":options.unlock_profitable,
        "allow_meme_resources":options.allow_meme_resources,
        "max_unlock_cost":options.max_unlock_cost,
        "dry_run":options.dry_run,
        "max_claim":options.max_claim
    })
}

impl Original {
    pub(crate) fn capture(
        store: &Store,
        revision: Option<&str>,
        source: Option<&Path>,
    ) -> Result<Self> {
        let original = Self::read_current(store, revision, source)?;
        original.recheck()?;
        Ok(original)
    }

    fn read_current(store: &Store, revision: Option<&str>, source: Option<&Path>) -> Result<Self> {
        let raw = read(&store.path)?;
        let actual = raw.as_ref().map(|bytes| digest(bytes));
        if actual.as_deref() != revision {
            return Err("Original battlepass revision changed".into());
        }
        let document = decode(raw.as_deref().map(Vec::as_slice))?;
        if document.schema != 1 || document.legacy_source.as_deref() != source {
            return Err("Original battlepass source changed".into());
        }
        let workspace = retain_workspace(store, &document, source, revision)?;
        // decode(None) contains editor defaults, not an actually saved raw row.
        let row = raw
            .as_ref()
            .and_then(|_| document.params.get("battlepass").cloned());
        let options = Options::original_known(row.as_ref())?;
        let mut files = BTreeMap::new();
        let mut originals = BTreeMap::new();
        if let Some(folder) = source {
            TowerPaidOrigin::check_source(folder)?;
            for name in ["task_params.json", "unattended_settings.json"] {
                let raw = read(&folder.join(name))?;
                let value = raw
                    .as_ref()
                    .map(|bytes| {
                        serde_json::from_slice::<Value>(
                            bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes),
                        )
                        .map_err(|_| "Original battlepass source is invalid".to_string())
                    })
                    .transpose()?;
                if value.as_ref().is_some_and(|value| !value.is_object())
                    || value.as_ref() != document.archive.get(name)
                {
                    return Err("Original battlepass source differs from protected archive".into());
                }
                files.insert(name.into(), raw.as_ref().map(|bytes| digest(bytes)));
                originals.insert(name, value);
            }
        }
        if read(&store.path)?.as_ref().map(|bytes| digest(bytes)) != actual {
            return Err("Original battlepass settings changed during capture".into());
        }
        Ok(Self {
            store: store.clone(),
            revision: actual,
            source: source.map(Path::to_path_buf),
            files,
            archive: document.archive,
            row,
            options,
            saved_care: document.care,
            original_params: originals.remove("task_params.json").flatten(),
            original_care: originals.remove("unattended_settings.json").flatten(),
            complete_daily_v8:None,
            workspace,
        })
    }

    pub(crate) fn options(&self) -> &Options {
        &self.options
    }

    /// Call only for an eligible junior activation, never for already-owned claims.
    pub(crate) fn activation_policy(
        &self,
        identity: &str,
    ) -> Result<Option<crate::spending::Policy>> {
        self.recheck()?;
        if self.options.preview()
            || !self.options.unlock_profitable
            || self.options.max_unlock_cost == 0
        {
            return Ok(None);
        }
        self.source.as_ref().ok_or_else(origin_error)?;
        let current=if self.complete_daily_v8.is_some(){Options::complete_daily(self.row.as_ref())?}else{
            let row=self.row.as_ref().filter(|row|row.is_object()).ok_or_else(origin_error)?;Options::original_known(Some(row))?
        };
        if current != self.options {
            return Err(origin_error());
        }
        if self.is_local_workspace() {
            return self.workspace_activation_policy(identity);
        }
        let original = explicit_policy(
            self.original_care.as_ref().ok_or_else(origin_error)?,
            identity,
        )?;
        let saved = explicit_policy(&self.saved_care, identity)?;
        if serde_json::to_value(&original).map_err(|_| origin_error())?
            != serde_json::to_value(&saved).map_err(|_| origin_error())?
        {
            return Err("Original and saved battlepass spending policies differ".into());
        }
        Ok(Some(original))
    }

    pub(crate) fn source(&self) -> Option<&Path> {
        self.source.as_deref()
    }

    pub(crate) fn is_local_workspace(&self) -> bool {
        self.workspace.is_some()
    }

    fn workspace_activation_policy(&self, identity: &str) -> Result<Option<crate::spending::Policy>> {
        let Some(policy) = self.workspace.as_ref().and_then(|value| value.policy.as_ref()) else {
            return Ok(None);
        };
        Ok(policy.select(identity)?
            .filter(|origin| origin.kind() == recruit_policy::OriginKind::ExplicitGuiSave)
            .map(|origin| origin.policy().clone()))
    }

    pub(crate) fn allows_activation(&self, identity: Option<&str>) -> bool {
        !self.is_local_workspace() || identity.map_or_else(
            || workspace_activation_saved(self.row.as_ref().and_then(Value::as_object)),
            |identity| self.workspace_activation_policy(identity).is_ok_and(|policy| policy.is_some()),
        )
    }

    pub(crate) fn check_workspace_owner(&self, owner: &recruit::LegacyCustody) -> Result<()> {
        let workspace = self.workspace.as_ref().ok_or_else(origin_error)?;
        if !owner.matches_workspace(&workspace.directory, &workspace.lock) {
            return Err(origin_error());
        }
        self.recheck()
    }

    pub(crate) fn evidence(&self) -> Value {
        let mut value=json!({"revision":self.revision,"sourceHashes":self.files,"options":option_values(&self.options),"row":self.row});
        if self.complete_daily_v8.is_some(){value["executionProfile"]=json!({"schema":1,"task":"battlepass","mode":"DAILY_V8"});}value
    }

    pub(crate) fn recheck(&self) -> Result<()> {
        let fresh=if let Some(effective)=&self.complete_daily_v8{Self::read_complete_daily_v8(&self.store,self.revision.as_deref(),self.source.as_deref(),effective)?}
            else{Self::read_current(&self.store,self.revision.as_deref(),self.source.as_deref())?};
        let same_workspace = match (&self.workspace, &fresh.workspace) {
            (None, None) => true,
            (Some(held), Some(fresh)) => {
                held.directory.id() == fresh.directory.id() && held.lock.mark() == fresh.lock.mark()
            }
            _ => false,
        };
        if fresh.row != self.row
            || fresh.files != self.files
            || fresh.archive != self.archive
            || fresh.options != self.options
            || fresh.saved_care != self.saved_care
            || fresh.original_params != self.original_params
            || fresh.original_care != self.original_care
            || !same_workspace
        {
            return Err("Original battlepass row/source changed".into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "pass_settings_tests.rs"]
mod tests;

impl Original{
    pub(crate) fn capture_complete_daily_v8(store:&Store,revision:Option<&str>,source:Option<&Path>,step:&crate::daily_complete::DailyStep)->Result<Self>{
        if step.key()!="battlepass"||!step.native_qualified()?{return Err("Foreign original DAILY battlepass source".into());}step.read_current(step.nonce())?;
        let value=Self::read_complete_daily_v8(store,revision,source,step.parameters()?)?;
        if value.row.as_ref().unwrap_or(&Value::Null)!=step.original_parameters()?{return Err("Original DAILY battlepass row differs from protected raw row".into());}
        value.recheck()?;step.read_current(step.nonce())?;Ok(value)
    }
    fn read_complete_daily_v8(store:&Store,revision:Option<&str>,source:Option<&Path>,expected:&Value) -> Result<Self> {
        let raw = read(&store.path)?;
        let actual = raw.as_ref().map(|bytes| digest(bytes));
        if actual.as_deref() != revision {
            return Err("Original battlepass revision changed".into());
        }
        let document = decode(raw.as_deref().map(Vec::as_slice))?;
        if document.schema != 1 || document.legacy_source.as_deref() != source {
            return Err("Original battlepass source changed".into());
        }
        let workspace = retain_workspace(store, &document, source, revision)?;
        // decode(None) contains editor defaults, not an actually saved raw row.
        let row = raw
            .as_ref()
            .and_then(|_| document.params.get("battlepass").cloned());
        let derived=Options::complete_daily_row(row.as_ref())?;
        if &derived!=expected{return Err("Original battlepass DAILY effective row differs from exact original recipe".into());}
        let options=Options::complete_daily(row.as_ref())?;
        let mut files = BTreeMap::new();
        let mut originals = BTreeMap::new();
        if let Some(folder) = source {
            TowerPaidOrigin::check_source(folder)?;
            for name in ["task_params.json", "unattended_settings.json"] {
                let raw = read(&folder.join(name))?;
                let value = raw
                    .as_ref()
                    .map(|bytes| {
                        serde_json::from_slice::<Value>(
                            bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes),
                        )
                        .map_err(|_| "Original battlepass source is invalid".to_string())
                    })
                    .transpose()?;
                if value.as_ref().is_some_and(|value| !value.is_object())
                    || value.as_ref() != document.archive.get(name)
                {
                    return Err("Original battlepass source differs from protected archive".into());
                }
                files.insert(name.into(), raw.as_ref().map(|bytes| digest(bytes)));
                originals.insert(name, value);
            }
        }
        if read(&store.path)?.as_ref().map(|bytes| digest(bytes)) != actual {
            return Err("Original battlepass settings changed during capture".into());
        }
        Ok(Self {
            store: store.clone(),
            revision: actual,
            source: source.map(Path::to_path_buf),
            files,
            archive: document.archive,
            row,
            options,
            saved_care: document.care,
            original_params: originals.remove("task_params.json").flatten(),
            original_care: originals.remove("unattended_settings.json").flatten(),
            complete_daily_v8:Some(derived),
            workspace,
        })
    }

}
