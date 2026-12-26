use serde_json::Value;

pub mod pixi;

use crate::config::schema::ManifestSpec;
use crate::core::errors::JtpError;
use crate::core::types::{AtlasResult, ManifestFile};

/// Ids of the supported spritesheet formats.
pub const FORMAT_IDS: [&str; 1] = ["pixi"];

/// A validated manifest spec, ready to write.
pub enum Manifest {
    Pixi(pixi::PixiOptions),
}

impl Manifest {
    pub fn build(&self, result: &AtlasResult) -> Vec<ManifestFile> {
        match self {
            Manifest::Pixi(options) => pixi::build(result, options),
        }
    }
}

/// Validates a manifest spec. Its file name follows `base_name` unless the spec sets one.
pub fn load(spec: &ManifestSpec, base_name: &str) -> Result<Manifest, JtpError> {
    let id = spec
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if id == "pixi" {
        let mut options = pixi::parse_options(spec).map_err(|issues| {
            JtpError::config(format!(
                "Invalid options for manifest \"pixi\": {}",
                issues.join("; ")
            ))
        })?;
        if !spec.contains_key("file") {
            options.file = format!("{base_name}.json");
        }
        return Ok(Manifest::Pixi(options));
    }
    Err(JtpError::config_with_hint(
        format!("Unknown manifest format \"{id}\""),
        format!("Available formats: {}", FORMAT_IDS.join(", ")),
    ))
}
