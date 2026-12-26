//! Config validation: collects every problem at once and reports it as
//! `path: message`, so `Invalid configuration` points at each bad field.

use serde_json::{Map, Value};

use super::schema::{
    AnimationOptions, AtlasOptions, Config, CropAnimations, CropMode, CropOptions, EncodeOptions,
    ManifestSpec, Naming, Output, PngEncodeOptions, SortMode,
};

pub type Issues = Vec<String>;

const ROOT_KEYS: [&str; 11] = [
    "include",
    "exclude",
    "inputs",
    "output",
    "atlas",
    "crop",
    "encode",
    "naming",
    "animations",
    "manifests",
    "concurrency",
];
const ATLAS_KEYS: [&str; 9] = [
    "maxWidth",
    "maxHeight",
    "powerOfTwo",
    "padding",
    "extrude",
    "allowRotation",
    "sort",
    "maxPages",
    "pageNaming",
];
const ANIMATION_KEYS: [&str; 6] = [
    "auto",
    "animatedFiles",
    "sequences",
    "sequencePattern",
    "minSequenceLength",
    "defaultFrameDuration",
];
const SORT_MODES: [SortMode; 4] = [
    SortMode::AreaDesc,
    SortMode::HeightDesc,
    SortMode::WidthDesc,
    SortMode::Name,
];

/// Every issue, or the typed config.
pub fn validate_config(merged: &Value) -> Result<Config, Issues> {
    let mut issues = Vec::new();
    let root = object(&mut issues, &[], Some(merged), &ROOT_KEYS);
    let field = |key: &str| root.and_then(|map| map.get(key));

    let config = Config {
        include: strings(&mut issues, &["include"], field("include"), 1).unwrap_or_default(),
        exclude: strings(&mut issues, &["exclude"], field("exclude"), 0).unwrap_or_default(),
        inputs: strings(&mut issues, &["inputs"], field("inputs"), 0).unwrap_or_default(),
        output: output(&mut issues, field("output")).unwrap_or(Output {
            dir: String::new(),
            name: String::new(),
        }),
        atlas: atlas(&mut issues, field("atlas"))
            .unwrap_or_else(|| super::schema::default_config().atlas),
        crop: crop(&mut issues, field("crop"))
            .unwrap_or_else(|| super::schema::default_config().crop),
        encode: encode(&mut issues, field("encode"))
            .unwrap_or_else(|| super::schema::default_config().encode),
        naming: naming(&mut issues, field("naming")).unwrap_or(Naming {
            template: String::new(),
            frame_template: String::new(),
        }),
        animations: animations(&mut issues, field("animations"))
            .unwrap_or_else(|| super::schema::default_config().animations),
        manifests: manifests(&mut issues, field("manifests")).unwrap_or_default(),
        concurrency: int(&mut issues, &["concurrency"], field("concurrency"), 1, 64).unwrap_or(8)
            as u32,
    };
    if issues.is_empty() {
        Ok(config)
    } else {
        Err(issues)
    }
}

fn output(issues: &mut Issues, value: Option<&Value>) -> Option<Output> {
    let map = object(issues, &["output"], value, &["dir", "name"])?;
    // Every field is checked even when a previous one failed, so the report lists all problems.
    let dir = string(issues, &["output", "dir"], map.get("dir"), 1);
    let name = string(issues, &["output", "name"], map.get("name"), 1);
    Some(Output {
        dir: dir?,
        name: name?,
    })
}

fn atlas(issues: &mut Issues, value: Option<&Value>) -> Option<AtlasOptions> {
    let map = object(issues, &["atlas"], value, &ATLAS_KEYS)?;
    let max_width = int(
        issues,
        &["atlas", "maxWidth"],
        map.get("maxWidth"),
        16,
        16384,
    );
    let max_height = int(
        issues,
        &["atlas", "maxHeight"],
        map.get("maxHeight"),
        16,
        16384,
    );
    let power_of_two = boolean(issues, &["atlas", "powerOfTwo"], map.get("powerOfTwo"));
    let padding = int(issues, &["atlas", "padding"], map.get("padding"), 0, 64);
    let extrude = int(issues, &["atlas", "extrude"], map.get("extrude"), 0, 8);
    let allow_rotation = boolean(
        issues,
        &["atlas", "allowRotation"],
        map.get("allowRotation"),
    );
    let sort = choose(
        issues,
        &["atlas", "sort"],
        map.get("sort"),
        &SortMode::OPTIONS,
    )
    .map(|index| SORT_MODES[index]);
    let max_pages = int(issues, &["atlas", "maxPages"], map.get("maxPages"), 1, 1024);
    let page_naming = string(issues, &["atlas", "pageNaming"], map.get("pageNaming"), 1);
    Some(AtlasOptions {
        max_width: max_width? as u32,
        max_height: max_height? as u32,
        power_of_two: power_of_two?,
        padding: padding? as u32,
        extrude: extrude? as u32,
        allow_rotation: allow_rotation?,
        sort: sort?,
        max_pages: max_pages? as u32,
        page_naming: page_naming?,
    })
}

fn crop(issues: &mut Issues, value: Option<&Value>) -> Option<CropOptions> {
    const MODES: [&str; 2] = ["auto", "none"];
    const ANIMATIONS: [&str; 2] = ["union", "per-frame"];
    let map = object(
        issues,
        &["crop"],
        value,
        &["mode", "threshold", "animations"],
    )?;
    let mode = choose(issues, &["crop", "mode"], map.get("mode"), &MODES).map(|index| {
        if index == 0 {
            CropMode::Auto
        } else {
            CropMode::None
        }
    });
    let threshold = int(issues, &["crop", "threshold"], map.get("threshold"), 0, 255);
    let animations = choose(
        issues,
        &["crop", "animations"],
        map.get("animations"),
        &ANIMATIONS,
    )
    .map(|index| {
        if index == 0 {
            CropAnimations::Union
        } else {
            CropAnimations::PerFrame
        }
    });
    Some(CropOptions {
        mode: mode?,
        threshold: threshold? as u32,
        animations: animations?,
    })
}

fn encode(issues: &mut Issues, value: Option<&Value>) -> Option<EncodeOptions> {
    let map = object(issues, &["encode"], value, &["format", "png"])?;
    let format = literal(issues, &["encode", "format"], map.get("format"), "png");
    let png = object(
        issues,
        &["encode", "png"],
        map.get("png"),
        &["compressionLevel"],
    );
    let compression_level = png.and_then(|png| {
        int(
            issues,
            &["encode", "png", "compressionLevel"],
            png.get("compressionLevel"),
            0,
            9,
        )
    });
    format?;
    Some(EncodeOptions {
        png: PngEncodeOptions {
            compression_level: compression_level? as u8,
        },
    })
}

fn naming(issues: &mut Issues, value: Option<&Value>) -> Option<Naming> {
    let map = object(issues, &["naming"], value, &["template", "frameTemplate"])?;
    let template = string(issues, &["naming", "template"], map.get("template"), 1);
    let frame_template = string(
        issues,
        &["naming", "frameTemplate"],
        map.get("frameTemplate"),
        1,
    );
    Some(Naming {
        template: template?,
        frame_template: frame_template?,
    })
}

fn animations(issues: &mut Issues, value: Option<&Value>) -> Option<AnimationOptions> {
    let map = object(issues, &["animations"], value, &ANIMATION_KEYS)?;
    let auto = boolean(issues, &["animations", "auto"], map.get("auto"));
    let animated_files = boolean(
        issues,
        &["animations", "animatedFiles"],
        map.get("animatedFiles"),
    );
    let sequences = boolean(issues, &["animations", "sequences"], map.get("sequences"));
    let sequence_pattern = string(
        issues,
        &["animations", "sequencePattern"],
        map.get("sequencePattern"),
        0,
    );
    let min_sequence_length = int(
        issues,
        &["animations", "minSequenceLength"],
        map.get("minSequenceLength"),
        2,
        u32::MAX as i64,
    );
    let default_frame_duration = number(
        issues,
        &["animations", "defaultFrameDuration"],
        map.get("defaultFrameDuration"),
        1.0,
    );
    Some(AnimationOptions {
        auto: auto?,
        animated_files: animated_files?,
        sequences: sequences?,
        sequence_pattern: sequence_pattern?,
        min_sequence_length: min_sequence_length? as u32,
        default_frame_duration: default_frame_duration?,
    })
}

fn manifests(issues: &mut Issues, value: Option<&Value>) -> Option<Vec<ManifestSpec>> {
    let items = array(issues, &["manifests"], value, 1)?;
    Some(
        items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let index = index.to_string();
                let path = ["manifests", index.as_str()];
                // A manifest spec carries `format` plus any options of that format.
                let spec = typed(issues, &path, Some(item), "an object")?.as_object()?;
                string(
                    issues,
                    &["manifests", index.as_str(), "format"],
                    spec.get("format"),
                    1,
                )?;
                Some(spec.clone())
            })
            .collect(),
    )
}

/// An object value; keys outside `known` are reported as unknown.
fn object<'a>(
    issues: &mut Issues,
    path: &[&str],
    value: Option<&'a Value>,
    known: &[&str],
) -> Option<&'a Map<String, Value>> {
    let Value::Object(map) = typed(issues, path, value, "an object")? else {
        return None;
    };
    for key in map.keys().filter(|key| !known.contains(&key.as_str())) {
        issues.push(format!("{}: unknown key \"{key}\"", label(path)));
    }
    Some(map)
}

pub(crate) fn string(
    issues: &mut Issues,
    path: &[&str],
    value: Option<&Value>,
    min_len: usize,
) -> Option<String> {
    let Value::String(text) = typed(issues, path, value, "a string")? else {
        return None;
    };
    if min_len > 0 && text.chars().count() < min_len {
        issues.push(format!("{}: must not be empty", label(path)));
        return None;
    }
    Some(text.clone())
}

fn strings(
    issues: &mut Issues,
    path: &[&str],
    value: Option<&Value>,
    min_items: usize,
) -> Option<Vec<String>> {
    let items = array(issues, path, value, min_items)?;
    Some(
        items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let index = index.to_string();
                string(issues, &[path, &[index.as_str()]].concat(), Some(item), 1)
            })
            .collect(),
    )
}

fn array<'a>(
    issues: &mut Issues,
    path: &[&str],
    value: Option<&'a Value>,
    min_items: usize,
) -> Option<&'a Vec<Value>> {
    let Value::Array(items) = typed(issues, path, value, "an array")? else {
        return None;
    };
    if items.len() < min_items {
        issues.push(format!("{}: must not be empty", label(path)));
        return None;
    }
    Some(items)
}

pub(crate) fn int(
    issues: &mut Issues,
    path: &[&str],
    value: Option<&Value>,
    min: i64,
    max: i64,
) -> Option<i64> {
    let Value::Number(number) = typed(issues, path, value, "a number")? else {
        return None;
    };
    let value = number.as_f64()?;
    if value.fract() != 0.0 {
        issues.push(format!("{}: expected an integer, got {value}", label(path)));
        return None;
    }
    if value < min as f64 {
        issues.push(format!(
            "{}: must be at least {min}, got {}",
            label(path),
            value as i64
        ));
        return None;
    }
    if value > max as f64 {
        issues.push(format!(
            "{}: must be at most {max}, got {}",
            label(path),
            value as i64
        ));
        return None;
    }
    Some(value as i64)
}

fn number(issues: &mut Issues, path: &[&str], value: Option<&Value>, min: f64) -> Option<f64> {
    let Value::Number(number) = typed(issues, path, value, "a number")? else {
        return None;
    };
    let value = number.as_f64()?;
    if value < min {
        issues.push(format!(
            "{}: must be at least {min}, got {value}",
            label(path)
        ));
        return None;
    }
    Some(value)
}

pub(crate) fn boolean(issues: &mut Issues, path: &[&str], value: Option<&Value>) -> Option<bool> {
    match typed(issues, path, value, "a boolean")? {
        Value::Bool(flag) => Some(*flag),
        _ => None,
    }
}

fn choose(
    issues: &mut Issues,
    path: &[&str],
    value: Option<&Value>,
    options: &[&str],
) -> Option<usize> {
    let text = string(issues, path, value, 0)?;
    match options.iter().position(|option| *option == text) {
        Some(index) => Some(index),
        None => {
            let expected = options
                .iter()
                .map(|option| format!("\"{option}\""))
                .collect::<Vec<_>>()
                .join(", ");
            issues.push(format!(
                "{}: unknown value \"{text}\", expected one of {expected}",
                label(path)
            ));
            None
        }
    }
}

fn literal(
    issues: &mut Issues,
    path: &[&str],
    value: Option<&Value>,
    expected: &str,
) -> Option<()> {
    if value.and_then(Value::as_str) == Some(expected) {
        Some(())
    } else {
        issues.push(format!(
            "{}: expected \"{expected}\", got {}",
            label(path),
            got(value)
        ));
        None
    }
}

/// The value when it has the expected JSON type, otherwise an issue naming what showed up instead.
fn typed<'a>(
    issues: &mut Issues,
    path: &[&str],
    value: Option<&'a Value>,
    expected: &str,
) -> Option<&'a Value> {
    if matches_type(value, expected) {
        return value;
    }
    issues.push(format!(
        "{}: expected {expected}, got {}",
        label(path),
        got(value)
    ));
    None
}

fn matches_type(value: Option<&Value>, expected: &str) -> bool {
    matches!(
        (value, expected),
        (Some(Value::Object(_)), "an object")
            | (Some(Value::Array(_)), "an array")
            | (Some(Value::String(_)), "a string")
            | (Some(Value::Number(_)), "a number")
            | (Some(Value::Bool(_)), "a boolean")
            | (Some(Value::Null), "null")
    )
}

fn got(value: Option<&Value>) -> String {
    match value {
        None => "nothing".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => format!("\"{text}\""),
        Some(Value::Array(_)) => "an array".to_string(),
        Some(Value::Object(_)) => "an object".to_string(),
    }
}

fn label(path: &[&str]) -> String {
    if path.is_empty() {
        "<root>".to_string()
    } else {
        path.join(".")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn issues(patch: Value) -> Issues {
        let mut merged = super::super::schema::default_config_value();
        super::super::load::deep_merge(&mut merged, &patch);
        validate_config(&merged).err().unwrap_or_default()
    }

    #[test]
    fn lists_every_problem_at_once() {
        assert_eq!(
            issues(
                json!({ "atlas": { "maxWidth": 1, "allowRotation": "yes" }, "concurrency": 0, "output": { "name": "" }, "crop": { "threshold": 999 } })
            ),
            [
                "output.name: must not be empty",
                "atlas.maxWidth: must be at least 16, got 1",
                "atlas.allowRotation: expected a boolean, got \"yes\"",
                "crop.threshold: must be at most 255, got 999",
                "concurrency: must be at least 1, got 0",
            ]
        );
        assert_eq!(
            issues(json!({ "atlas": { "padding": 2.5 } })),
            ["atlas.padding: expected an integer, got 2.5"]
        );
        assert_eq!(
            issues(json!({ "atlas": { "sort": "size" } })),
            [
                "atlas.sort: unknown value \"size\", expected one of \"area-desc\", \"height-desc\", \"width-desc\", \"name\""
            ]
        );
        assert_eq!(
            issues(json!({ "encode": { "format": "webp" } })),
            ["encode.format: expected \"png\", got \"webp\""]
        );
        assert_eq!(
            issues(json!({ "include": [] })),
            ["include: must not be empty"]
        );
        assert_eq!(
            issues(json!({ "manifests": [{ "format": "" }] })),
            ["manifests.0.format: must not be empty"]
        );
        assert_eq!(
            issues(json!({ "atlas": 5 })),
            ["atlas: expected an object, got 5"]
        );
        assert_eq!(
            issues(json!({ "atlas": { "maxWidth": "2048" } })),
            ["atlas.maxWidth: expected a number, got \"2048\""]
        );
        assert_eq!(
            issues(json!({ "concurrency": 2.5 })),
            ["concurrency: expected an integer, got 2.5"]
        );
    }

    #[test]
    fn unknown_keys_are_rejected() {
        assert_eq!(
            issues(json!({ "encode": { "png": { "palette": 256 } } })),
            ["encode.png: unknown key \"palette\""]
        );
        assert!(issues(json!({ "atlas": { "padding": 0 } })).is_empty());
    }

    #[test]
    fn defaults_validate() {
        assert_eq!(
            validate_config(&super::super::schema::default_config_value()),
            Ok(super::super::schema::default_config())
        );
    }
}
