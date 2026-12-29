use flate2::read::GzDecoder;
use std::io::{self, Read};
use std::sync::OnceLock;

pub(crate) fn gunzip_bytes(compressed: &[u8]) -> Result<Vec<u8>, io::Error> {
    let mut decoder = GzDecoder::new(compressed);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out)?;
    Ok(out)
}

pub(crate) fn gunzip_str(compressed: &[u8]) -> Result<String, io::Error> {
    let bytes = gunzip_bytes(compressed)?;
    String::from_utf8(bytes).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

pub(crate) fn festival_quests_str() -> Result<&'static str, String> {
    static CACHE: OnceLock<Result<String, String>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            gunzip_str(include_bytes!("../../../data/gz/festival-quests.json.gz"))
                .map_err(|err| format!("failed to decompress festival-quests.json.gz: {err}"))
        })
        .as_deref()
        .map_err(Clone::clone)
}

pub(crate) fn battlepass_rules_bytes() -> Result<&'static [u8], String> {
    static CACHE: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            gunzip_bytes(include_bytes!("../../../data/gz/battlepass-rules.json.gz"))
                .map_err(|err| format!("failed to decompress battlepass-rules.json.gz: {err}"))
        })
        .as_deref()
        .map_err(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_assets_match_canonical_json_byte_for_byte() {
        let cases: &[(&str, &[u8], &[u8])] = &[
            (
                "festivalclaim-native-rules.json",
                include_bytes!("../../../data/gz/festivalclaim-native-rules.json.gz"),
                include_bytes!("../../../data/festivalclaim-native-rules.json"),
            ),
            (
                "labyrinth-native-rules.json",
                include_bytes!("../../../data/gz/labyrinth-native-rules.json.gz"),
                include_bytes!("../../../data/labyrinth-native-rules.json"),
            ),
            (
                "festival-quests.json",
                include_bytes!("../../../data/gz/festival-quests.json.gz"),
                include_bytes!("../../../data/festival-quests.json"),
            ),
            (
                "interstellar-native-rules.json",
                include_bytes!("../../../data/gz/interstellar-native-rules.json.gz"),
                include_bytes!("../../../data/interstellar-native-rules.json"),
            ),
            (
                "battlepass-rules.json",
                include_bytes!("../../../data/gz/battlepass-rules.json.gz"),
                include_bytes!("../../../data/battlepass-rules.json"),
            ),
            (
                "element-native-rules.json",
                include_bytes!("../../../data/gz/element-native-rules.json.gz"),
                include_bytes!("../../../data/element-native-rules.json"),
            ),
            (
                "new-order-rules.json",
                include_bytes!("../../../data/gz/new-order-rules.json.gz"),
                include_bytes!("../../../data/new-order-rules.json"),
            ),
            (
                "guildsecret-native-rules.json",
                include_bytes!("../../../data/gz/guildsecret-native-rules.json.gz"),
                include_bytes!("../../../data/guildsecret-native-rules.json"),
            ),
        ];

        for (name, compressed, expected) in cases {
            let actual = gunzip_bytes(compressed)
                .unwrap_or_else(|err| panic!("failed to gunzip {name}: {err}"));
            assert_eq!(
                actual.as_slice(),
                *expected,
                "decompressed bytes mismatch for {name}"
            );
        }

        assert_eq!(
            festival_quests_str().expect("festival_quests_str").as_bytes(),
            include_bytes!("../../../data/festival-quests.json")
        );
        assert_eq!(
            battlepass_rules_bytes().expect("battlepass_rules_bytes"),
            include_bytes!("../../../data/battlepass-rules.json")
        );
    }
}
