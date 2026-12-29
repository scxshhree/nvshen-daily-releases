//! Python39 Unicode13 matching, preserving its full casefold and unknown scalars.
use super::*;
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    unicode_version: String,
    assigned: Vec<[u32; 2]>,
    alnum: Vec<[u32; 2]>,
    printable: Vec<[u32; 2]>,
    decimal: Vec<[u32; 2]>,
    whitespace: Vec<[u32; 2]>,
}
fn data() -> &'static Data {
    static DATA: std::sync::OnceLock<Data> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let value: Data =
            serde_json::from_str(include_str!("unicode13.json")).expect("Unicode13 ranges");
        assert_eq!(value.unicode_version, "13.0.0");
        value
    })
}
fn in_ranges(c: char, rows: &[[u32; 2]]) -> bool {
    let cp = u32::from(c);
    rows.binary_search_by(|r| {
        if r[1] < cp {
            std::cmp::Ordering::Less
        } else if r[0] > cp {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    })
    .is_ok()
}
pub(super) fn printable(text: &str) -> bool {
    text.chars().all(|c| in_ranges(c, &data().printable))
}
fn normalized(text: &str) -> Result<String> {
    let nfkc = icu_normalizer::ComposingNormalizerBorrowed::new_nfkc();
    let mut result = String::new();
    let mut known = String::new();
    for c in text.chars() {
        if in_ranges(c, &data().assigned) {
            known.push(c);
        } else {
            if !known.is_empty() {
                result.push_str(&nfkc.normalize(&known));
                known.clear();
            }
            result.push(c);
        }
    }
    if !known.is_empty() {
        result.push_str(&nfkc.normalize(&known));
    }
    crate::legacy_history::full_casefold(result.trim_matches(|c| in_ranges(c, &data().whitespace)))
        .map_err(|_| bad())
}
fn key(text: &str) -> Result<String> {
    let text = normalized(text)?;
    let mut chars = text.char_indices();
    let mut through = None;
    if chars.next().is_some_and(|(_, c)| c == '[') {
        let mut next = chars.next();
        if next.is_some_and(|(_, c)| c == 's') {
            next = chars.next();
        }
        let mut count = 0;
        while let Some((_, c)) = next {
            if !in_ranges(c, &data().decimal) {
                break;
            }
            count += 1;
            next = chars.next();
        }
        if count > 0 {
            if let Some((index, ']')) = next {
                through = Some(index + 1);
            }
        }
    }
    let text = through.map_or(text.as_str(), |start| {
        text[start..].trim_start_matches(|c| in_ranges(c, &data().whitespace))
    });
    Ok(text
        .chars()
        .filter(|c| in_ranges(*c, &data().alnum))
        .collect())
}
pub(super) fn matches(fragment: &str, name: &str, fuzzy: bool) -> Result<bool> {
    let left = normalized(fragment)?;
    let right = normalized(name)?;
    if !fuzzy {
        return Ok(left == right);
    }
    let plain = key(fragment)?;
    Ok(right.contains(&left) || !plain.is_empty() && key(name)?.contains(&plain))
}
