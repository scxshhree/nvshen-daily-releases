//! Original rows and source bytes, never the GUI projection.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    GuildBox,
    GuildWar,
}

impl Route {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::GuildBox => "guildbox",
            Self::GuildWar => "guildwar",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) enabled: bool,
    pub(crate) dry: bool,
}

impl Options {
    fn parse(route: Route, value: Option<&Value>) -> Result<Self> {
        let empty = serde_json::Map::new();
        let row = match value {
            None => &empty,
            Some(value) => value
                .as_object()
                .ok_or("Original guild box row is invalid")?,
        };
        let boolean = |key, default| {
            row.get(key).map_or(Ok(default), |value| {
                value
                    .as_bool()
                    .ok_or("Original guild box option is invalid".to_string())
            })
        };
        let dry = boolean("dry_run", false)?;
        let enabled = boolean(
            if route == Route::GuildBox {
                "claim_war"
            } else {
                "claim_box"
            },
            true,
        )?;
        let unsupported = match route {
            Route::GuildBox => {
                let voyage = boolean("claim_voyage", true)?;
                let buff = boolean("add_buff", false)?;
                let buy = boolean("buy_count", false)?;
                voyage || buff || buy
            }
            Route::GuildWar => {
                let fight = boolean("fight", false)?;
                for (key, default, low, high) in [
                    ("difficulty", 1, 1, 3),
                    ("max_fight", 1, 0, 5),
                    ("wait_seconds", 180, 1, 600),
                ] {
                    let value = row
                        .get(key)
                        .map_or(Some(default), Value::as_u64)
                        .filter(|value| (low..=high).contains(value));
                    if value.is_none() {
                        return Err("Original guild war numeric option is invalid".into());
                    }
                }
                fight
            }
        };
        if unsupported && !dry {
            return Err("The selected mixed guild task needs unimplemented modes".into());
        }
        Ok(Self { enabled, dry })
    }
}

#[derive(Clone)]
pub(crate) struct Original {
    store: Store,
    revision: Option<String>,
    source: Option<PathBuf>,
    source_files: BTreeMap<String, Option<String>>,
    row: Option<Value>,
    route: Route,
    options: Options,
}

impl Original {
    pub(crate) fn capture(
        store: &Store,
        revision: Option<&str>,
        source: Option<&Path>,
        route: Route,
    ) -> Result<Self> {
        let raw = read(&store.path)?;
        let actual = raw.as_ref().map(|bytes| digest(bytes));
        if actual.as_deref() != revision {
            return Err("Original guild settings revision changed".into());
        }
        let doc = decode(raw.as_deref().map(Vec::as_slice))?;
        if doc.legacy_source.as_deref() != source {
            return Err("Original guild settings source changed".into());
        }
        let row = doc.params.get(route.key()).cloned();
        let options = Options::parse(route, row.as_ref())?;
        let mut source_files = BTreeMap::new();
        if let Some(folder) = source {
            TowerPaidOrigin::check_source(folder)?;
            let directory = super::source_files::Directory::capture(folder)?;
            for name in ["task_params.json", "unattended_settings.json"] {
                let path = folder.join(name);
                publication::check_clear(&path)?;
                let file = super::source_files::SourceFile::capture(&path, MAX_BYTES as u64)?;
                super::source_files::verify_source_config(&doc, &directory, name, file.as_ref())
                    .map_err(|_| "Original guild source differs from archive")?;
                source_files.insert(name.into(), file.map(|file| file.mark().hash().to_owned()));
            }
            directory.recheck()?;
        }
        Ok(Self {
            store: store.clone(),
            revision: actual,
            source: source.map(Path::to_path_buf),
            source_files,
            row,
            route,
            options,
        })
    }

    pub(crate) fn recheck(&self) -> Result<()> {
        let fresh = Self::capture(
            &self.store,
            self.revision.as_deref(),
            self.source.as_deref(),
            self.route,
        )?;
        if fresh.row != self.row
            || fresh.options != self.options
            || fresh.source_files != self.source_files
        {
            return Err("Original guild box row/source changed".into());
        }
        Ok(())
    }

    pub(crate) fn options(&self) -> &Options {
        &self.options
    }
    pub(crate) fn source(&self) -> Option<&Path> {
        self.source.as_deref()
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"route":self.route.key(),"revision":self.revision,"sourceHashes":self.source_files,
            "enabled":self.options.enabled,"dry":self.options.dry})
    }
}

#[cfg(test)]
#[path = "guildwar_box_tests.rs"]
mod tests;
