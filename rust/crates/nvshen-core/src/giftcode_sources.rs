//! Local supplied-code plans. This module has no session, journal or redemption sender.
use crate::free_rewards::{Kind, ResultSummary};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub const CODE_TEXT_MAX_BYTES: usize = 65_536;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct CanonicalCode(String);
impl CanonicalCode {
    fn checked(value: String) -> Result<Self, String> {
        if value.is_empty()
            || value.len() > 128
            || !value.as_bytes()[0].is_ascii_alphanumeric()
            || !value.bytes().all(|byte| {
                byte.is_ascii_uppercase() || byte.is_ascii_digit() || b"_-".contains(&byte)
            })
        {
            return Err("禮包碼格式无效，未生成兑换清单".into());
        }
        Ok(Self(value))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl<'de> Deserialize<'de> for CanonicalCode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::checked(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    codes: String,
    codes_file: String,
    dry_run: bool,
    #[serde(default = "read_directory_default")]
    read_directory_codes: bool,
}
fn read_directory_default() -> bool {
    true
}
impl Options {
    pub fn from_saved(value: &Value) -> Result<Self, String> {
        let options: Self = serde_json::from_value(value.clone())
            .map_err(|_| "禮包碼保存参数必须为完整的清单、文件和预览开关")?;
        if options.codes.len() > CODE_TEXT_MAX_BYTES || options.codes_file.len() > 4096 {
            return Err("禮包碼清单或文件路径过长".into());
        }
        Ok(options)
    }
    pub fn dry(&self) -> bool {
        self.dry_run
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Rules {
    schema: u8,
    defaults: Vec<CanonicalCode>,
    max_codes: usize,
    max_file_bytes: usize,
    python_unicode_version: String,
    whitespace: BTreeSet<u32>,
    line_breaks: BTreeSet<u32>,
    uppercase_ascii: BTreeMap<String, String>,
    sources: BTreeMap<String, String>,
}
fn rules() -> Result<&'static Rules, String> {
    static RULES: OnceLock<Result<Rules, String>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let value: Rules =
                serde_json::from_str(include_str!("../../../data/giftcode-source-rules.json"))
                    .map_err(|_| "禮包碼解析规则不完整")?;
            if value.schema != 1
                || value.defaults.is_empty()
                || value.max_codes != 200
                || value.max_file_bytes != CODE_TEXT_MAX_BYTES
                || value.python_unicode_version.is_empty()
                || value.whitespace.is_empty()
                || value.line_breaks.is_empty()
                || value.sources.is_empty()
                || value.sources.values().any(|hash| {
                    hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
                || value.uppercase_ascii.iter().any(|(point, text)| {
                    point.parse::<u32>().ok().and_then(char::from_u32).is_none()
                        || text.is_empty()
                        || !text.bytes().all(|byte| {
                            byte.is_ascii_uppercase()
                                || byte.is_ascii_digit()
                                || b"_-".contains(&byte)
                        })
                })
            {
                return Err("禮包碼解析规则无效".into());
            }
            Ok(value)
        })
        .as_ref()
        .map_err(Clone::clone)
}
fn trim<'a>(text: &'a str, rules: &Rules) -> &'a str {
    text.trim_matches(|char: char| rules.whitespace.contains(&u32::from(char)))
}
fn normalize(text: &str, rules: &Rules) -> Result<CanonicalCode, String> {
    let text = trim(text, rules).trim_matches([',', ';', '"', '\'']);
    let mut upper = String::new();
    for char in text.chars() {
        if char.is_ascii() {
            upper.push(char.to_ascii_uppercase());
        } else if let Some(converted) = rules.uppercase_ascii.get(&u32::from(char).to_string()) {
            upper.push_str(converted);
        } else {
            return Err("禮包碼包含不支持的字符".into());
        }
        if upper.len() > 128 {
            return Err("禮包碼超过128个字符".into());
        }
    }
    CanonicalCode::checked(upper)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    name: String,
    bytes: usize,
    sha256: String,
}
#[derive(Debug)]
pub struct Plan {
    codes: Vec<CanonicalCode>,
    sources: Vec<Source>,
}
impl Plan {
    #[cfg(test)]
    pub(crate) fn synthetic(codes: &[&str]) -> Self {
        Self {
            codes: codes
                .iter()
                .map(|code| CanonicalCode::checked((*code).to_owned()).unwrap())
                .collect(),
            sources: Vec::new(),
        }
    }
    pub fn codes(&self) -> &[CanonicalCode] {
        &self.codes
    }
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }
}
struct CodeFile {
    codes: Vec<String>,
}
impl<'de> Deserialize<'de> for CodeFile {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CodeFileVisitor;
        impl<'de> serde::de::Visitor<'de> for CodeFileVisitor {
            type Value = CodeFile;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a supplied code library")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Self::Value, M::Error> {
                let mut seen = BTreeSet::new();
                let mut codes = None;
                while let Some(key) = map.next_key::<String>()? {
                    if !seen.insert(key.clone()) {
                        return Err(serde::de::Error::custom("duplicate library field"));
                    }
                    if key == "codes" {
                        codes = Some(map.next_value::<Vec<String>>()?);
                    } else {
                        map.next_value::<serde::de::IgnoredAny>()?;
                    }
                }
                Ok(CodeFile {
                    codes: codes.ok_or_else(|| serde::de::Error::missing_field("codes"))?,
                })
            }
        }
        deserializer.deserialize_map(CodeFileVisitor)
    }
}
fn file_text(raw: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(raw))
        .map_err(|_| "禮包碼文件不是有效UTF-8".into())
}

fn read_file(path: &Path, rules: &Rules) -> Result<(String, Source), String> {
    crate::accounts::no_redirect(path).map_err(|_| "禮包碼文件路径不可用")?;
    let file = File::open(path).map_err(|_| "禮包碼文件无法读取")?;
    let before = file.metadata().map_err(|_| "禮包碼文件状态无法读取")?;
    if !before.is_file() || before.len() > rules.max_file_bytes as u64 {
        return Err("禮包碼文件不是普通文件或超过64KB".into());
    }
    let mut raw = Vec::new();
    let mut file = file.take(rules.max_file_bytes as u64 + 1);
    file.read_to_end(&mut raw)
        .map_err(|_| "禮包碼文件无法完整读取")?;
    let after = file
        .get_ref()
        .metadata()
        .map_err(|_| "禮包碼文件状态无法读取")?;
    if raw.len() > rules.max_file_bytes
        || before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
        || raw.len() as u64 != after.len()
    {
        return Err("禮包碼文件过大或读取期间发生变化".into());
    }
    let text = file_text(&raw)?.to_owned();
    let source = Source {
        name: path
            .file_name()
            .ok_or("禮包碼文件名称无效")?
            .to_string_lossy()
            .into_owned(),
        bytes: raw.len(),
        sha256: format!("{:x}", Sha256::digest(&raw)),
    };
    Ok((text, source))
}
fn add(
    values: impl IntoIterator<Item = String>,
    rules: &Rules,
    codes: &mut Vec<CanonicalCode>,
    seen: &mut BTreeSet<CanonicalCode>,
) -> Result<(), String> {
    for value in values {
        let code = normalize(&value, rules)?;
        if seen.insert(code.clone()) {
            codes.push(code);
            if codes.len() > rules.max_codes {
                return Err("禮包碼超过本轮上限200个".into());
            }
        }
    }
    Ok(())
}

fn text_codes<'a>(text: &'a str, rules: &'a Rules) -> impl Iterator<Item = String> + 'a {
    text.split(|char: char| rules.line_breaks.contains(&u32::from(char)))
        .map(|line| trim(line, rules))
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
}

fn inline_codes<'a>(text: &'a str, rules: &'a Rules) -> impl Iterator<Item = String> + 'a {
    text.split(|char: char| [',', ';'].contains(&char) || rules.whitespace.contains(&u32::from(char)))
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

pub fn merge_selected_text(raw: &[u8], inline: &str) -> Result<String, String> {
    let rules = rules()?;
    if raw.len() > rules.max_file_bytes || inline.len() > CODE_TEXT_MAX_BYTES {
        return Err("礼包码清单或文件超过64KB".into());
    }
    let mut codes = Vec::new();
    let mut seen = BTreeSet::new();
    add(text_codes(file_text(raw)?, rules), rules, &mut codes, &mut seen)?;
    if codes.is_empty() {
        return Err("所选文件没有礼包码，未更改参数".into());
    }
    add(inline_codes(inline, rules), rules, &mut codes, &mut seen)?;
    seen.extend(rules.defaults.iter().cloned());
    if seen.len() > rules.max_codes {
        return Err("禮包碼超过本轮上限200个".into());
    }
    Ok(codes.iter().map(CanonicalCode::as_str).collect::<Vec<_>>().join("\n"))
}

fn load(root: &Path, options: &Options, defaults: &[CanonicalCode]) -> Result<Plan, String> {
    let rules = rules()?;
    crate::accounts::no_redirect(root).map_err(|_| "请先选择有效的旧版设置目录")?;
    if !root.is_dir() {
        return Err("请先导入旧版设置，禮包碼文件目录尚未确认".into());
    }
    let mut codes = Vec::new();
    let mut seen = BTreeSet::new();
    let mut paths = BTreeSet::new();
    let mut sources = Vec::new();
    add(
        defaults.iter().map(|code| code.as_str().to_owned()),
        rules,
        &mut codes,
        &mut seen,
    )?;
    let json_path = root.join("gift_codes.json");
    if options.read_directory_codes && json_path.try_exists().map_err(|_| "禮包碼库路径无法读取")? {
        let (text, source) = read_file(&json_path, rules)?;
        let values: CodeFile = serde_json::from_str(&text).map_err(|_| "禮包碼库结构无效")?;
        add(values.codes, rules, &mut codes, &mut seen)?;
        sources.push(source);
    }
    let mut text_paths: Vec<(PathBuf, bool)> = ["giftcodes.txt", "gift_codes.txt"]
        .into_iter()
        .filter(|_| options.read_directory_codes)
        .map(|name| (root.join(name), false))
        .collect();
    let explicit = trim(&options.codes_file, rules);
    if !explicit.is_empty() {
        let path = Path::new(explicit);
        let selected = if path.is_absolute() {
            path.into()
        } else {
            root.join(path)
        };
        let item = (selected, true);
        // A retained explicit table must win over its namesake in a newly selected directory.
        if let Some(slot) = text_paths.iter_mut().find(|(automatic, _)| {
            path.is_absolute()
                && automatic
                    .file_name()
                    .zip(path.file_name())
                    .is_some_and(|(name, leaf)| {
                        name == leaf || cfg!(windows) && name.eq_ignore_ascii_case(leaf)
                    })
        }) {
            *slot = item;
        } else {
            text_paths.push(item);
        }
    }
    for (path, required) in text_paths {
        crate::accounts::no_redirect(&path).map_err(|_| "禮包碼文件路径不可用")?;
        if !path.try_exists().map_err(|_| "禮包碼文件路径无法读取")? {
            if required {
                return Err("指定的禮包碼文件不存在".into());
            }
            continue;
        }
        let absolute = path.canonicalize().map_err(|_| "禮包碼文件路径无法确认")?;
        if !paths.insert(absolute) {
            continue;
        }
        let (text, source) = read_file(&path, rules)?;
        add(text_codes(&text, rules), rules, &mut codes, &mut seen)?;
        sources.push(source);
    }
    add(
        inline_codes(&options.codes, rules),
        rules,
        &mut codes,
        &mut seen,
    )?;
    Ok(Plan { codes, sources })
}
pub fn load_plan(root: &Path, options: &Options) -> Result<Plan, String> {
    load(root, options, &rules()?.defaults)
}

pub(crate) fn freeze_directory_codes(root: &Path, row: &mut Value) -> Result<(), String> {
    let input = row.as_object_mut().ok_or("礼包码原设置不是对象")?;
    let mut normalized = json!({"codes":"","codes_file":"","dry_run":true});
    for (key, value) in normalized.as_object_mut().unwrap() {
        if let Some(saved) = input.get(key) {
            *value = saved.clone();
        }
    }
    if let Some(saved) = input.get("read_directory_codes") {
        normalized["read_directory_codes"] = saved.clone();
    }
    let options = Options::from_saved(&normalized)?;
    // An inline-only row already has a portable plan.
    let rules = rules()?;
    let explicit = trim(&options.codes_file, rules);
    if !options.read_directory_codes && explicit.is_empty() {
        return Ok(());
    }
    let plan = load(root, &options, &rules.defaults)?;
    let codes = plan.codes.iter().filter(|code| !rules.defaults.contains(code)).map(CanonicalCode::as_str)
        .collect::<Vec<_>>().join("\n");
    input.insert("codes".into(), json!(codes));
    input.insert("codes_file".into(), json!(""));
    input.insert("read_directory_codes".into(), json!(false));
    Ok(())
}
pub fn preview(plan: &Plan) -> ResultSummary {
    let mut result = ResultSummary::queried(
        "giftcode",
        format!("禮包碼预览 {} 个；未发起登录或兑换", plan.codes.len()),
        vec![],
    );
    result.kind = Kind::Skipped;
    result.evidence.push(json!({
        "codes":plan.codes,"sources":plan.sources,"loginRequested":false,
        "gameplayWrites":0,"rewardDeliveryVerified":false
    }));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn options(extra: &str, file: &str) -> Options {
        Options::from_saved(&json!({"codes":extra,"codes_file":file,"dry_run":true})).unwrap()
    }
    fn defaults() -> Vec<CanonicalCode> {
        vec![CanonicalCode::checked("FIXTURE_A".into()).unwrap()]
    }
    #[test]
    fn python_normalization_parity_and_canonical_reopen_validation() {
        let contract: Value =
            serde_json::from_str(include_str!("../../../data/giftcode-source-contract.json"))
                .unwrap();
        for case in contract["cases"].as_array().unwrap() {
            let mut codes = vec![];
            let mut seen = BTreeSet::new();
            let outcome = add(
                case["input"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|value| value.as_str().unwrap().to_owned()),
                rules().unwrap(),
                &mut codes,
                &mut seen,
            );
            assert_eq!(outcome.is_ok(), case["valid"], "{case}");
            if outcome.is_ok() {
                assert_eq!(json!(codes), case["normalized"]);
            }
        }
        assert!(serde_json::from_value::<CanonicalCode>(json!("lower")).is_err());
        assert!(serde_json::from_value::<CanonicalCode>(json!("_PREFIX")).is_err());
    }
    #[test]
    fn exact_options_and_local_preview_never_create_runtime_files() {
        for value in [
            json!({}),
            json!({"codes":"","codes_file":"","dry_run":1}),
            json!({"codes":"","codes_file":"","dry_run":true,"claim":true}),
        ] {
            assert!(Options::from_saved(&value).is_err());
        }
        let folder = tempfile::tempdir().unwrap();
        let before = std::fs::read_dir(folder.path()).unwrap().count();
        let plan = load(folder.path(), &options("fixture_b", ""), &defaults()).unwrap();
        assert!(options("", "").dry());
        let result = preview(&plan);
        assert_eq!(result.kind, Kind::Skipped);
        assert_eq!(result.done, 0);
        assert_eq!(plan.codes().len(), 2);
        assert!(plan.sources().is_empty());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), before);
    }
    #[test]
    fn source_order_bom_comments_unicode_breaks_and_path_aliases_are_preserved() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(
            folder.path().join("gift_codes.json"),
            b"\xef\xbb\xbf{\"codes\":[\"FIXTURE_JSON\"]}",
        )
        .unwrap();
        std::fs::write(
            folder.path().join("giftcodes.txt"),
            " # comment\r\nfixture_text\u{2028}fixture_a\n",
        )
        .unwrap();
        std::fs::write(folder.path().join("gift_codes.txt"), "fixture_second\n").unwrap();
        let plan = load(
            folder.path(),
            &options("fixture_inline;fixture_json", "./giftcodes.txt"),
            &defaults(),
        )
        .unwrap();
        assert_eq!(
            plan.codes
                .iter()
                .map(CanonicalCode::as_str)
                .collect::<Vec<_>>(),
            [
                "FIXTURE_A",
                "FIXTURE_JSON",
                "FIXTURE_TEXT",
                "FIXTURE_SECOND",
                "FIXTURE_INLINE"
            ]
        );
        assert_eq!(plan.sources.len(), 3);
    }

    #[test]
    fn retained_explicit_table_does_not_read_a_same_named_automatic_table() {
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        let leaf = if cfg!(windows) {
            "GIFTCODES.TXT"
        } else {
            "giftcodes.txt"
        };
        let selected = old.path().join(leaf);
        std::fs::write(&selected, b"FIXTURE_ORIGINAL").unwrap();
        std::fs::write(new.path().join("giftcodes.txt"), b"FIXTURE_COLLISION").unwrap();
        std::fs::write(new.path().join("gift_codes.txt"), b"FIXTURE_SECOND").unwrap();
        let options = options("FIXTURE_INLINE", selected.to_str().unwrap());
        let plan = load(new.path(), &options, &defaults()).unwrap();
        assert_eq!(
            plan.codes().iter().map(CanonicalCode::as_str).collect::<Vec<_>>(),
            ["FIXTURE_A", "FIXTURE_ORIGINAL", "FIXTURE_SECOND", "FIXTURE_INLINE"]
        );
        assert_eq!(plan.sources().len(), 2);
        std::fs::remove_file(selected).unwrap();
        assert!(load(new.path(), &options, &defaults()).is_err());
    }

    #[test]
    fn relative_subdirectory_table_still_extends_automatic_tables() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("extra")).unwrap();
        std::fs::write(root.path().join("giftcodes.txt"), b"FIXTURE_AUTO").unwrap();
        std::fs::write(root.path().join("extra/giftcodes.txt"), b"FIXTURE_EXTRA").unwrap();
        let plan = load(
            root.path(),
            &options("", "extra/giftcodes.txt"),
            &defaults(),
        )
        .unwrap();
        assert_eq!(
            plan.codes().iter().map(CanonicalCode::as_str).collect::<Vec<_>>(),
            ["FIXTURE_A", "FIXTURE_AUTO", "FIXTURE_EXTRA"]
        );
    }

    #[test]
    fn selected_text_merges_into_portable_inline_codes_in_redemption_order() {
        let root = tempfile::tempdir().unwrap();
        let raw = "\u{feff}# note\r\nfixture_first\u{2028}FiXtUrE_REPEAT\n";
        let previous = "fixture_repeat; fixture_last";
        let path = root.path().join("external.txt");
        std::fs::write(&path, raw).unwrap();
        let original = load(root.path(), &options(previous, "external.txt"), &defaults()).unwrap();
        let merged = merge_selected_text(raw.as_bytes(), previous).unwrap();
        assert_eq!(merged, "FIXTURE_FIRST\nFIXTURE_REPEAT\nFIXTURE_LAST");
        std::fs::remove_file(path).unwrap();
        let portable = load(root.path(), &options(&merged, ""), &defaults()).unwrap();
        assert_eq!(portable.codes(), original.codes());
    }

    #[test]
    fn selected_text_rejects_empty_invalid_and_oversized_lists() {
        for raw in [
            &b"# only a comment\r\n"[..],
            &b"not a code\n"[..],
            &[0xff][..],
            &vec![b'A'; CODE_TEXT_MAX_BYTES + 1],
        ] {
            assert!(merge_selected_text(raw, "FIXTURE_INLINE").is_err());
        }
        let too_many = (0..201).map(|i| format!("FIXTURE_{i}")).collect::<Vec<_>>().join("\n");
        assert!(merge_selected_text(too_many.as_bytes(), "").is_err());
        assert!(merge_selected_text(b"FIXTURE_VALID", "bad/code").is_err());
    }
    #[test]
    fn bad_or_missing_explicit_sources_never_fall_back_to_defaults() {
        let folder = tempfile::tempdir().unwrap();
        assert!(load(folder.path(), &options("", "missing.txt"), &defaults()).is_err());
        std::fs::write(
            folder.path().join("gift_codes.json"),
            "{\"codes\":[],\"codes\":[]}",
        )
        .unwrap();
        assert!(load(folder.path(), &options("", ""), &defaults()).is_err());
        std::fs::write(folder.path().join("gift_codes.json"), "{\"codes\":[7]}").unwrap();
        assert!(load(folder.path(), &options("", ""), &defaults()).is_err());
        std::fs::remove_file(folder.path().join("gift_codes.json")).unwrap();
        std::fs::write(folder.path().join("giftcodes.txt"), vec![b'A'; 65537]).unwrap();
        assert!(load(folder.path(), &options("", ""), &defaults()).is_err());
    }
    #[test]
    fn distinct_code_budget_is_enforced_after_ordered_deduplication() {
        let folder = tempfile::tempdir().unwrap();
        let inline = (0..200)
            .map(|index| format!("FIXTURE_{index}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(
            load(folder.path(), &options(&inline, ""), &[])
                .unwrap()
                .codes
                .len(),
            200
        );
        assert!(load(folder.path(), &options(&(inline + " EXTRA"), ""), &[]).is_err());
    }
    #[test]
    fn library_metadata_is_allowed_but_duplicate_top_level_fields_are_rejected() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("gift_codes.json");
        std::fs::write(&path, r#"{"codes":["FIXTURE_B"],"note":"local metadata"}"#).unwrap();
        assert_eq!(
            load(folder.path(), &options("", ""), &defaults())
                .unwrap()
                .codes
                .len(),
            2
        );
        std::fs::write(&path, r#"{"codes":[],"note":1,"note":2}"#).unwrap();
        assert!(load(folder.path(), &options("", ""), &defaults()).is_err());
    }
    #[test]
    fn exact_file_size_utf8_and_immutable_loaded_plan_are_checked() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("giftcodes.txt");
        let maximum = " ".repeat(65536 - 9) + "FIXTURE_X";
        std::fs::write(&path, &maximum).unwrap();
        let plan = load(folder.path(), &options("", ""), &defaults()).unwrap();
        assert_eq!(plan.sources[0].bytes, 65536);
        assert_eq!(plan.codes[1].as_str(), "FIXTURE_X");
        let observed = plan.sources[0].sha256.clone();
        std::fs::write(&path, b"FIXTURE_CHANGED").unwrap();
        assert_eq!(plan.codes[1].as_str(), "FIXTURE_X");
        assert_eq!(plan.sources[0].sha256, observed);
        std::fs::write(&path, vec![0xff]).unwrap();
        assert!(load(folder.path(), &options("", ""), &defaults()).is_err());
        assert!(load(
            &folder.path().join("missing"),
            &options("", ""),
            &defaults()
        )
        .is_err());
    }
}

pub(crate) fn migration_file_path(raw:&str)->Result<&str,String>{Ok(trim(raw,rules()?))}
