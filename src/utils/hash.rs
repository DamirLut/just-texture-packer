use serde_json::Value;
use sha2::{Digest, Sha256};

/// Lower-case hex digest of `parts` hashed one after another.
pub fn sha256_hex(parts: &[&[u8]]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Compact JSON with object keys sorted, the way the input hash is derived from a config.
pub fn stable_stringify(value: &Value) -> String {
    serde_json::to_string(&sorted(value)).expect("serializing a Value cannot fail")
}

fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
            keys.sort();
            keys.into_iter()
                .map(|key| (key.to_string(), sorted(&map[key])))
                .collect::<serde_json::Map<String, Value>>()
                .into()
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

/// `JSON.stringify(value, null, 2)`.
pub fn pretty_json(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("serializing a Value cannot fail")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stable_stringify_sorts_keys() {
        assert_eq!(
            stable_stringify(&json!({ "b": 1, "a": { "d": 2, "c": [3, { "f": 4, "e": 5 }] } })),
            r#"{"a":{"c":[3,{"e":5,"f":4}],"d":2},"b":1}"#
        );
    }

    #[test]
    fn sha256_is_stable() {
        assert_eq!(sha256_hex(&[b"a", b"b"]), sha256_hex(&[b"ab"]));
        assert_ne!(sha256_hex(&[b"a"]), sha256_hex(&[b"b"]));
        assert_eq!(
            sha256_hex(&[b"abc"]),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn matches_the_digests_recorded_from_the_typescript_implementation() {
        let fixtures: Value =
            serde_json::from_str(include_str!("../../tests/parity/hash-fixtures.json"))
                .expect("valid fixtures");
        for fixture in fixtures.as_array().expect("array of fixtures") {
            let version = fixture["version"].as_str().expect("version");
            let mut input = version.as_bytes().to_vec();
            input.extend(stable_stringify(&fixture["config"]).into_bytes());
            for part in fixture["parts"].as_array().expect("parts") {
                input.extend(part.as_str().expect("string").as_bytes());
            }
            assert_eq!(
                sha256_hex(&[&input]),
                fixture["expected"].as_str().expect("expected"),
                "fixture for version {version}"
            );
        }
    }

    #[test]
    fn pretty_json_indents_like_javascript() {
        assert_eq!(
            pretty_json(&json!({ "a": [1, 2], "b": {}, "c": "x\ny" })),
            "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {},\n  \"c\": \"x\\ny\"\n}"
        );
    }
}
