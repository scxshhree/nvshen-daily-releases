//! Access to Python execution history, never gameplay receipts.
use flate2::read::MultiGzDecoder;
use crate::diagnostic_redaction::{private_key, scrub_unbound};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};
use thiserror::Error;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

#[cfg(any(windows, target_os = "android"))]
mod archive;

const CASEFOLD_EXPORT: &str = include_str!("../../../data/legacy-casefold.json");
const CASEFOLD_SHA256: &str = "698CC8965BF7E0E3DE22EE278A288003834F908730D9450A7FC72548E7160341";
const MAX_BYTES: usize = 8_000_000;
const SCAN_BYTES: usize = 64_000_000;
const SCAN_FILES: usize = 5000;

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("legacy history query is invalid")]
    Query,
    #[error("legacy history source is unavailable or redirected")]
    Source,
    #[error("legacy history record is invalid or too large")]
    Record,
    #[error("legacy history read was cancelled")]
    Cancelled,
    #[error("the bound legacy history source changed")]
    SourceChanged,
    #[error("legacy history archiving is unavailable on this platform")]
    ArchiveUnavailable,
    #[error("legacy history Unicode casefold contract is invalid")]
    Casefold,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    pub offset: u32,
    pub limit: u16,
    pub label: String,
    pub date_from: String,
    pub date_to: String,
    pub issues_only: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub source: String,
    pub at: String,
    pub label: String,
    pub kind: String,
    pub state: String,
    pub has_issue: bool,
    pub readable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub rows: Vec<Summary>,
    pub scanned: usize,
    pub matched: usize,
    pub next_offset: Option<u32>,
    pub complete: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub source: String,
    pub decoded_sha256: String,
    pub details: Value,
}

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveReport {
    pub archived: usize,
    pub skipped: usize,
}

impl Record {
    fn summary(&self) -> Summary {
        let state = self.details["result"]["state"].as_str().unwrap_or("");
        Summary {
            source: self.source.clone(),
            at: self.details["at"].as_str().unwrap().into(),
            label: self.details["label"].as_str().unwrap().into(),
            kind: self.details["kind"].as_str().unwrap().into(),
            state: state.into(),
            has_issue: !state.starts_with('\u{2705}'),
            readable: true,
        }
    }
}

fn clean(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                if private_key(key) {
                    *value = Value::String("[redacted]".into());
                } else {
                    clean(value);
                }
            }
        }
        Value::Array(values) => values.iter_mut().for_each(clean),
        Value::String(text) => *text = scrub_unbound(text).unwrap_or_else(|_| "[redacted]".into()),
        _ => {}
    }
}

fn details_from(bytes: &[u8]) -> Result<Value, Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Record);
    }
    let details: Value = serde_json::from_slice(bytes).map_err(|_| Error::Record)?;
    if !details.is_object()
        || details["schema"].as_u64() != Some(1)
        || !details["result"].is_object()
        || !details["logs"].is_array()
        || ["at", "label", "kind"]
            .iter()
            .any(|key| !details[*key].is_string())
    {
        return Err(Error::Record);
    }
    chrono::DateTime::parse_from_rfc3339(details["at"].as_str().unwrap())
        .map_err(|_| Error::Record)?;
    Ok(details)
}

fn parse(source: &str, bytes: &[u8]) -> Result<Record, Error> {
    let mut details = details_from(bytes)?;
    clean(&mut details);
    Ok(Record {
        source: source.into(),
        decoded_sha256: format!("{:X}", Sha256::digest(bytes)),
        details,
    })
}

fn valid_key(key: &str) -> bool {
    if key.len() > 512
        || key.contains(['\\', ':'])
        || key
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return false;
    }
    let parts: Vec<_> = Path::new(key).components().collect();
    match parts.as_slice() {
        [Component::Normal(name)] => name
            .to_str()
            .is_some_and(|name| name.ends_with(".json") && name.len() > ".json".len()),
        [Component::Normal(folder), Component::Normal(name)] if *folder == "archive" => name
            .to_str()
            .is_some_and(|name| name.ends_with(".json.gz") && name.len() > ".json.gz".len()),
        _ => false,
    }
}

fn date(text: &str) -> Result<Option<chrono::NaiveDate>, Error> {
    if text.is_empty() {
        return Ok(None);
    }
    let value = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| Error::Query)?;
    if value.format("%Y-%m-%d").to_string() != text {
        return Err(Error::Query);
    }
    Ok(Some(value))
}

fn basename(key: &str) -> &str {
    key.rsplit('/').next().unwrap()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FoldSource {
    path: String,
    bytes: u64,
    sha256: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FoldRuntime {
    implementation: String,
    version: Vec<u16>,
    full_version: String,
    unicode_data_version: String,
    executable: FoldSource,
    python_dll: FoldSource,
    unicode_data: FoldSource,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FoldExample {
    source: String,
    folded: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FoldExport {
    schema: u8,
    kind: String,
    semantics: Value,
    runtime: FoldRuntime,
    authority: FoldSource,
    exporter: FoldSource,
    scalar_count: u32,
    mapping_count: usize,
    maximum_expansion: usize,
    mappings: Vec<(u32, String)>,
    examples: Vec<FoldExample>,
}

#[derive(Debug)]
struct CasefoldRules {
    mappings: Vec<(u32, String)>,
}

fn fold_source_matches(source: &FoldSource, path: &str, bytes: u64, sha256: &str) -> bool {
    source.path == path && source.bytes == bytes && source.sha256 == sha256
}

impl CasefoldRules {
    fn from_export(source: &str) -> Result<Self, Error> {
        if format!("{:X}", Sha256::digest(source.as_bytes())) != CASEFOLD_SHA256 {
            return Err(Error::Casefold);
        }
        let value = serde_json::from_str(source).map_err(|_| Error::Casefold)?;
        Self::from_document(value)
    }

    fn from_document(value: Value) -> Result<Self, Error> {
        let export: FoldExport = serde_json::from_value(value).map_err(|_| Error::Casefold)?;
        let runtime = &export.runtime;
        if export.schema != 1
            || export.kind != "python39-full-default-casefold"
            || export.semantics
                != serde_json::json!({
                    "source":"chr(codepoint).casefold()", "unmapped":"identity",
                    "normalization":"none", "locale":"default", "surrogates":"excluded"
                })
            || export.scalar_count != 1_112_064
            || export.mapping_count != 1490
            || export.mappings.len() != export.mapping_count
            || export.maximum_expansion != 3
            || export.examples.len() != 11
            || runtime.implementation != "cpython"
            || runtime.version != [3, 9, 6]
            || runtime.full_version
                != "3.9.6 (tags/v3.9.6:db3ff76, Jun 28 2021, 15:26:21) [MSC v.1929 64 bit (AMD64)]"
            || runtime.unicode_data_version != "13.0.0"
            || !fold_source_matches(
                &runtime.executable,
                "C:/Users/demo_user/AppData/Local/Programs/Python/Python39/python.exe",
                101608,
                "0FE699E2CB61A2CBE449A34EEE56BD6175FBEB6EE7DC1261B0C338574C010D2B",
            )
            || !fold_source_matches(
                &runtime.python_dll,
                "C:/Users/demo_user/AppData/Local/Programs/Python/Python39/python39.dll",
                4485864,
                "F8172151D11BCF934F2A7518CD0D834E3F079BD980391E9DA147CE4CFF72C366",
            )
            || !fold_source_matches(
                &runtime.unicode_data,
                "C:/Users/demo_user/AppData/Local/Programs/Python/Python39/DLLs/unicodedata.pyd",
                1121512,
                "E3AB6E5749A64E04EE8547F71748303BA159DD68DFC402CB69356F35E645BADD",
            )
            || !fold_source_matches(
                &export.authority,
                "bot/run_history.py",
                6168,
                "F7C86169E29671AF174A142B30C788AC6C7E43B6E40258E9440246C941B142A9",
            )
            || !fold_source_matches(
                &export.exporter,
                "reports/tauri-legacy-history-20261105/casefold02/export_casefold.py",
                4330,
                "1F0AE6759B64AF98EE6E39A158EFCDF980661F5A2C1316FA92CA52A5B90DCB65",
            )
        {
            return Err(Error::Casefold);
        }
        let mut previous = None;
        let mut maximum_expansion = 0;
        for (scalar, folded) in &export.mappings {
            let original = char::from_u32(*scalar).ok_or(Error::Casefold)?;
            let length = folded.chars().count();
            if previous.is_some_and(|previous| previous >= *scalar)
                || length == 0
                || length > 3
                || folded.chars().eq(std::iter::once(original))
            {
                return Err(Error::Casefold);
            }
            previous = Some(*scalar);
            maximum_expansion = maximum_expansion.max(length);
        }
        if maximum_expansion != export.maximum_expansion {
            return Err(Error::Casefold);
        }
        let rules = Self {
            mappings: export.mappings,
        };
        if rules
            .mappings
            .iter()
            .any(|(_, folded)| rules.apply(folded) != *folded)
            || export
                .examples
                .iter()
                .any(|example| rules.apply(&example.source) != example.folded)
        {
            return Err(Error::Casefold);
        }
        Ok(rules)
    }

    fn apply(&self, text: &str) -> String {
        let mut output = String::with_capacity(text.len());
        for scalar in text.chars() {
            match self
                .mappings
                .binary_search_by_key(&u32::from(scalar), |row| row.0)
            {
                Ok(index) => output.push_str(&self.mappings[index].1),
                Err(_) => output.push(scalar),
            }
        }
        output
    }
}

pub(crate) fn full_casefold(text: &str) -> Result<String, Error> {
    static RULES: OnceLock<Result<CasefoldRules, Error>> = OnceLock::new();
    let rules = RULES
        .get_or_init(|| CasefoldRules::from_export(CASEFOLD_EXPORT))
        .as_ref()
        .map_err(|error| *error)?;
    Ok(rules.apply(text))
}

pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: &Path) -> Self {
        Self { root: root.into() }
    }

    fn checked(&self) -> Result<(), Error> {
        crate::accounts::no_redirect(&self.root).map_err(|_| Error::Source)?;
        if self.root.exists() && !self.root.is_dir() {
            return Err(Error::Source);
        }
        Ok(())
    }

    fn load(&self, key: &str) -> Result<(Record, usize), Error> {
        if !valid_key(key) {
            return Err(Error::Source);
        }
        self.checked()?;
        let path = self.root.join(key);
        crate::accounts::no_redirect(&path).map_err(|_| Error::Source)?;
        let file = File::open(&path).map_err(|_| Error::Source)?;
        let metadata = file.metadata().map_err(|_| Error::Source)?;
        if !metadata.is_file() || metadata.len() > MAX_BYTES as u64 {
            return Err(Error::Record);
        }
        let mut raw = Zeroizing::new(Vec::new());
        if key.ends_with(".json.gz") {
            MultiGzDecoder::new(file)
                .take(MAX_BYTES as u64 + 1)
                .read_to_end(&mut raw)
                .map_err(|_| Error::Record)?;
        } else {
            file.take(MAX_BYTES as u64 + 1)
                .read_to_end(&mut raw)
                .map_err(|_| Error::Record)?;
        }
        crate::accounts::no_redirect(&path).map_err(|_| Error::Source)?;
        self.checked()?;
        let record = parse(key, &raw)?;
        Ok((record, raw.len()))
    }

    pub fn read(&self, source: &str) -> Result<Record, Error> {
        self.load(source).map(|row| row.0)
    }

    /// Compress direct legacy JSON records strictly older than 30 days.
    /// `current` revalidates the caller's bound settings source before publication.
    #[cfg(any(windows, target_os = "android"))]
    pub fn archive_old(
        &self,
        now: chrono::DateTime<chrono::Utc>,
        cancel: &CancellationToken,
        current: impl Fn() -> bool,
    ) -> Result<ArchiveReport, Error> {
        archive::run(self, now, cancel, current)
    }

    #[cfg(not(any(windows, target_os = "android")))]
    pub fn archive_old(
        &self,
        _now: chrono::DateTime<chrono::Utc>,
        _cancel: &CancellationToken,
        _current: impl Fn() -> bool,
    ) -> Result<ArchiveReport, Error> {
        Err(Error::ArchiveUnavailable)
    }

    fn sources(&self) -> Result<Vec<String>, Error> {
        self.checked()?;
        if !self.root.exists() {
            return Ok(vec![]);
        }
        let mut keys = vec![];
        for folder in ["", "archive"] {
            let path = self.root.join(folder);
            crate::accounts::no_redirect(&path).map_err(|_| Error::Source)?;
            if !path.exists() {
                continue;
            }
            if !path.is_dir() {
                return Err(Error::Source);
            }
            for entry in fs::read_dir(path).map_err(|_| Error::Source)? {
                let entry = entry.map_err(|_| Error::Source)?;
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let key = if folder.is_empty() {
                    name.into()
                } else {
                    format!("archive/{name}")
                };
                if valid_key(&key) {
                    keys.push(key);
                    if keys.len() > 100_000 {
                        return Err(Error::Source);
                    }
                }
            }
        }
        keys.sort_by(|left, right| {
            basename(right)
                .cmp(basename(left))
                .then_with(|| left.cmp(right))
        });
        Ok(keys)
    }

    pub fn list(&self, query: &Query, cancel: &CancellationToken) -> Result<Page, Error> {
        let from = date(&query.date_from)?;
        let to = date(&query.date_to)?;
        if query.limit == 0
            || query.limit > 200
            || query.offset > 100_000
            || query.label.len() > 512
            || from.zip(to).is_some_and(|(from, to)| from > to)
        {
            return Err(Error::Query);
        }
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let sources = self.sources()?;
        let start = query.offset as usize;
        let mut position = start.min(sources.len());
        let label = full_casefold(&query.label)?;
        let mut rows = vec![];
        let mut bytes = 0usize;
        let mut scanned = 0usize;
        let mut matched = 0usize;
        while position < sources.len() && scanned < SCAN_FILES && bytes <= SCAN_BYTES - MAX_BYTES {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let source = &sources[position];
            position += 1;
            scanned += 1;
            let summary = match self.load(source) {
                Ok((record, decoded)) => {
                    bytes += decoded;
                    record.summary()
                }
                Err(_) => {
                    bytes += MAX_BYTES;
                    Summary {
                        source: source.clone(),
                        at: String::new(),
                        label: source.clone(),
                        kind: String::new(),
                        state: "record unreadable; source retained".into(),
                        has_issue: true,
                        readable: false,
                    }
                }
            };
            let day = summary
                .at
                .get(..10)
                .and_then(|value| date(value).ok().flatten());
            if (!label.is_empty() && !full_casefold(&summary.label)?.contains(&label))
                || (query.issues_only && !summary.has_issue)
                || (from.is_some() && day.zip(from).is_none_or(|(day, from)| day < from))
                || (to.is_some() && day.zip(to).is_none_or(|(day, to)| day > to))
            {
                continue;
            }
            matched += 1;
            rows.push(summary);
            if rows.len() == query.limit as usize {
                break;
            }
        }
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        self.checked()?;
        let complete = position == sources.len();
        Ok(Page {
            rows,
            scanned,
            matched,
            next_offset: (!complete).then_some(position as u32),
            complete,
        })
    }
}

#[cfg(test)]
#[path = "legacy_history_tests.rs"]
mod tests;
