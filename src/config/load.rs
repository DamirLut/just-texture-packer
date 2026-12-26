use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::schema::{self, Config};
use crate::cli::args::FlagValue;
use crate::core::errors::JtpError;
use crate::utils::paths::resolve;

/// Searched in the input folder root, first match wins.
pub const CONFIG_CANDIDATES: [&str; 3] = ["packer.config.json", "jtp.config.json", ".jtp.json"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CliOverrides {
    pub config: Option<FlagValue>,
    pub out: Option<FlagValue>,
    pub name: Option<FlagValue>,
    pub formats: Option<FlagValue>,
    pub max_width: Option<FlagValue>,
    pub max_height: Option<FlagValue>,
    pub padding: Option<FlagValue>,
    pub extrude: Option<FlagValue>,
    pub crop: Option<bool>,
    pub animations: Option<bool>,
}

pub struct LoadedConfig {
    pub config: Config,
    /// Directory the config belongs to; relative paths in the config use it.
    pub base_dir: PathBuf,
    pub config_path: Option<PathBuf>,
}

/// CLI flags win over the config file, the config file wins over the defaults.
pub fn load_config(root_dir: &Path, overrides: &CliOverrides) -> Result<LoadedConfig, JtpError> {
    let root = resolve(root_dir);
    let config_path = match &overrides.config {
        Some(FlagValue::Text(path)) => {
            let path = resolve(Path::new(path));
            if !crate::utils::fs::file_exists(&path) {
                return Err(JtpError::config(format!(
                    "Config not found: {}",
                    path.display()
                )));
            }
            Some(path)
        }
        _ => find_config(&root),
    };

    let raw = match &config_path {
        Some(path) => read_config(path)?,
        None => Map::new(),
    };
    let merged = merge(schema::default_config_value(), raw, overrides);
    let config = super::validate::validate_config(&merged).map_err(|issues| {
        let location = match &config_path {
            Some(path) => format!(" in {}", path.display()),
            None => String::new(),
        };
        let listed = issues
            .iter()
            .map(|issue| format!("  • {issue}"))
            .collect::<Vec<_>>()
            .join("\n");
        JtpError::config_with_hint(
            format!("Invalid configuration{location}:\n{listed}"),
            "Check the config schema in README.md.",
        )
    })?;

    let base_dir = match &config_path {
        Some(path) => path.parent().map(Path::to_path_buf).unwrap_or(root),
        None => root,
    };
    Ok(LoadedConfig {
        config,
        base_dir,
        config_path,
    })
}

fn find_config(root: &Path) -> Option<PathBuf> {
    CONFIG_CANDIDATES
        .iter()
        .map(|candidate| root.join(candidate))
        .find(|path| crate::utils::fs::file_exists(path))
}

fn read_config(path: &Path) -> Result<Map<String, Value>, JtpError> {
    let cannot_load = |error: &dyn std::fmt::Display| {
        JtpError::config(format!("Cannot load config {}: {error}", path.display()))
    };
    let text = std::fs::read_to_string(path).map_err(|error| cannot_load(&error))?;
    let value: Value = serde_json::from_str(&text).map_err(|error| cannot_load(&error))?;
    // Anything but an object behaves like an empty config, as spreading it did before.
    Ok(value.as_object().cloned().unwrap_or_default())
}

/// Defaults, the config file and the CLI overrides in one object, ready for validation.
pub fn merge(defaults: Value, raw: Map<String, Value>, overrides: &CliOverrides) -> Value {
    let mut merged = defaults;
    deep_merge(&mut merged, &Value::Object(apply_overrides(raw, overrides)));
    merged
}

/// The raw config with the CLI overrides applied; they win over the file.
pub fn apply_overrides(
    mut raw: Map<String, Value>,
    overrides: &CliOverrides,
) -> Map<String, Value> {
    let flag = |value: &Option<FlagValue>| value.as_ref().map(FlagValue::to_json);

    let mut atlas = section(&raw, "atlas");
    for (key, value) in [
        ("maxWidth", &overrides.max_width),
        ("maxHeight", &overrides.max_height),
        ("padding", &overrides.padding),
        ("extrude", &overrides.extrude),
    ] {
        if let Some(value) = flag(value) {
            atlas.insert(key.to_string(), value);
        }
    }
    put(&mut raw, "atlas", atlas);

    let mut output = section(&raw, "output");
    match &overrides.out {
        Some(FlagValue::Text(dir)) => {
            output.insert(
                "dir".to_string(),
                Value::String(resolve(Path::new(dir)).display().to_string()),
            );
        }
        Some(other) => {
            output.insert("dir".to_string(), other.to_json());
        }
        None => {}
    }
    if let Some(value) = flag(&overrides.name) {
        output.insert("name".to_string(), value);
    }
    put(&mut raw, "output", output);

    let mut crop = section(&raw, "crop");
    if let Some(enabled) = overrides.crop {
        crop.insert(
            "mode".to_string(),
            Value::String(if enabled { "auto" } else { "none" }.to_string()),
        );
    }
    put(&mut raw, "crop", crop);

    let mut animations = section(&raw, "animations");
    if let Some(auto) = overrides.animations {
        animations.insert("auto".to_string(), Value::Bool(auto));
    }
    put(&mut raw, "animations", animations);

    if let Some(FlagValue::List(formats)) = &overrides.formats
        && !formats.is_empty()
    {
        let existing = raw
            .get("manifests")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let manifests = formats
            .iter()
            .map(|format| {
                existing
                    .iter()
                    .find(|entry| {
                        entry.get("format").and_then(Value::as_str) == Some(format.as_str())
                    })
                    .cloned()
                    .unwrap_or_else(|| {
                        Value::Object(Map::from_iter([(
                            "format".to_string(),
                            Value::String(format.clone()),
                        )]))
                    })
            })
            .collect();
        raw.insert("manifests".to_string(), Value::Array(manifests));
    }

    raw
}

fn section(raw: &Map<String, Value>, key: &str) -> Map<String, Value> {
    raw.get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn put(raw: &mut Map<String, Value>, key: &str, patch: Map<String, Value>) {
    if !patch.is_empty() {
        raw.insert(key.to_string(), Value::Object(patch));
    }
}

/// Objects are merged key by key, everything else (arrays included) is replaced.
pub fn deep_merge(base: &mut Value, patch: &Value) {
    let (Some(base_map), Some(patch_map)) = (base.as_object_mut(), patch.as_object()) else {
        *base = patch.clone();
        return;
    };
    for (key, value) in patch_map {
        match base_map.get_mut(key) {
            Some(current) if current.is_object() && value.is_object() => deep_merge(current, value),
            _ => {
                base_map.insert(key.clone(), value.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deep_merge_merges_objects_and_replaces_arrays() {
        let mut base = json!({ "a": { "b": 1, "c": 2 }, "list": [1, 2] });
        deep_merge(&mut base, &json!({ "a": { "c": 3 }, "list": [9] }));
        assert_eq!(base, json!({ "a": { "b": 1, "c": 3 }, "list": [9] }));
    }

    #[test]
    fn flags_win_over_the_file() {
        let overrides = CliOverrides {
            padding: Some(FlagValue::Number(3.0)),
            max_width: Some(FlagValue::Number(512.0)),
            formats: Some(FlagValue::List(vec!["pixi".to_string()])),
            name: Some(FlagValue::Text("sheet".to_string())),
            crop: Some(false),
            ..CliOverrides::default()
        };
        let merged = apply_overrides(
            json!({ "atlas": { "padding": 7 }, "manifests": [{ "format": "pixi", "version": 7 }] })
                .as_object()
                .expect("object")
                .clone(),
            &overrides,
        );
        assert_eq!(merged["atlas"]["padding"], 3);
        assert_eq!(merged["atlas"]["maxWidth"], 512);
        assert_eq!(merged["manifests"][0]["version"], 7);
        assert_eq!(merged["output"]["name"], "sheet");
        assert_eq!(merged["crop"]["mode"], "none");
    }

    #[test]
    fn defaults_merge_into_a_valid_config() {
        let merged = merge(
            schema::default_config_value(),
            Map::new(),
            &CliOverrides::default(),
        );
        assert!(super::super::validate::validate_config(&merged).is_ok());
    }
}
