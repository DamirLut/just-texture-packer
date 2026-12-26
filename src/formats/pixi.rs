use serde_json::{Map, Value, json};

use crate::config::schema::ManifestSpec;
use crate::config::validate::{Issues, boolean, int, string};
use crate::core::types::{AtlasResult, Contents, ManifestFile, Rect};
use crate::utils::hash::pretty_json;
use crate::utils::json_number;

/// Options of the `pixi` spritesheet format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixiOptions {
    /// Manifest file name of the first page; the others get `-2`, `-3`, …
    pub file: String,
    /// PixiJS major version written into `meta.version`.
    pub version: i64,
    /// Write the `animations` map.
    pub include_animations: bool,
    /// Add durations and fps to `meta.animations` (extra, ignored by Pixi).
    pub include_animation_meta: bool,
    /// Base app name written into `meta.app`.
    pub app: String,
}

/// Validates the options of a manifest spec, filling in the defaults.
pub fn parse_options(spec: &ManifestSpec) -> Result<PixiOptions, Issues> {
    let mut merged = spec.clone();
    for (key, default) in [
        ("file", json!("atlas.json")),
        ("version", json!(8)),
        ("includeAnimations", json!(true)),
        ("includeAnimationMeta", json!(true)),
        ("app", json!("just-texture-packer")),
    ] {
        merged.entry(key.to_string()).or_insert(default);
    }

    let mut issues = Vec::new();
    let options = PixiOptions {
        file: string(&mut issues, &["file"], merged.get("file"), 1).unwrap_or_default(),
        version: int(
            &mut issues,
            &["version"],
            merged.get("version"),
            5,
            i64::MAX,
        )
        .unwrap_or(8),
        include_animations: boolean(
            &mut issues,
            &["includeAnimations"],
            merged.get("includeAnimations"),
        )
        .unwrap_or(true),
        include_animation_meta: boolean(
            &mut issues,
            &["includeAnimationMeta"],
            merged.get("includeAnimationMeta"),
        )
        .unwrap_or(true),
        app: string(&mut issues, &["app"], merged.get("app"), 0).unwrap_or_default(),
    };
    if issues.is_empty() {
        Ok(options)
    } else {
        Err(issues)
    }
}

/// One PixiJS spritesheet JSON per atlas page.
pub fn build(result: &AtlasResult, options: &PixiOptions) -> Vec<ManifestFile> {
    let manifest_files: Vec<String> = (0..result.pages.len())
        .map(|index| page_manifest_name(&options.file, index))
        .collect();

    result
        .pages
        .iter()
        .enumerate()
        .map(|(page_index, page)| {
            let frames: Map<String, Value> = result
                .frames
                .iter()
                .filter(|entry| entry.page == page_index)
                .map(|entry| {
                    (
                        entry.name.clone(),
                        json!({
                            "frame": rect(entry.frame),
                            "rotated": entry.rotated,
                            "trimmed": entry.trimmed,
                            "spriteSourceSize": {
                                "x": entry.source_offset_x,
                                "y": entry.source_offset_y,
                                "w": entry.frame.w,
                                "h": entry.frame.h,
                            },
                            "sourceSize": { "w": entry.source_size.w, "h": entry.source_size.h },
                        }),
                    )
                })
                .collect();

            let related: Vec<&str> = manifest_files
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != page_index)
                .map(|(_, file)| file.as_str())
                .collect();

            let mut meta = Map::new();
            meta.insert("app".to_string(), Value::String(options.app.clone()));
            meta.insert(
                "version".to_string(),
                Value::String(options.version.to_string()),
            );
            meta.insert("image".to_string(), Value::String(page.file.clone()));
            meta.insert("format".to_string(), Value::String("RGBA8888".to_string()));
            meta.insert(
                "size".to_string(),
                json!({ "w": page.width, "h": page.height }),
            );
            meta.insert("scale".to_string(), Value::String(result.scale.to_string()));
            meta.insert("hash".to_string(), Value::String(result.hash.clone()));
            meta.insert("generated".to_string(), json!(result.generated));
            if !related.is_empty() {
                meta.insert("related_multi_packs".to_string(), json!(related));
            }

            let mut manifest = Map::new();
            manifest.insert("frames".to_string(), Value::Object(frames));
            manifest.insert("meta".to_string(), Value::Object(meta.clone()));
            if options.include_animations && !result.animations.is_empty() {
                let animations: Map<String, Value> = result
                    .animations
                    .iter()
                    .map(|animation| (animation.name.clone(), json!(animation.frames)))
                    .collect();
                manifest.insert("animations".to_string(), Value::Object(animations));
                if options.include_animation_meta {
                    let details: Map<String, Value> = result
                        .animations
                        .iter()
                        .map(|animation| {
                            (
                                animation.name.clone(),
                                json!({
                                    "frames": animation.frames.len(),
                                    "duration": json_number(animation.duration),
                                    "fps": json_number(animation.fps),
                                }),
                            )
                        })
                        .collect();
                    meta.insert("animations".to_string(), Value::Object(details));
                    manifest.insert("meta".to_string(), Value::Object(meta));
                }
            }

            ManifestFile {
                file: manifest_files[page_index].clone(),
                contents: Contents::Text(format!("{}\n", pretty_json(&Value::Object(manifest)))),
            }
        })
        .collect()
}

fn rect(rect: Rect) -> Value {
    json!({ "x": rect.x, "y": rect.y, "w": rect.w, "h": rect.h })
}

/// `atlas.json` + page 1 -> `atlas-2.json`.
pub fn page_manifest_name(base: &str, index: usize) -> String {
    if index == 0 {
        return base.to_string();
    }
    let suffix = format!("-{}", index + 1);
    match base.rfind('.') {
        Some(dot) => format!("{}{suffix}{}", &base[..dot], &base[dot..]),
        None => format!("{base}{suffix}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::{AtlasAnimationInfo, AtlasFrameEntry, AtlasPageInfo};

    fn result() -> AtlasResult {
        AtlasResult {
            pages: vec![
                AtlasPageInfo {
                    index: 0,
                    file: "atlas.png".to_string(),
                    width: 32,
                    height: 16,
                },
                AtlasPageInfo {
                    index: 1,
                    file: "atlas-2.png".to_string(),
                    width: 8,
                    height: 8,
                },
            ],
            frames: vec![AtlasFrameEntry {
                name: "ui/button".to_string(),
                page: 0,
                frame: Rect {
                    x: 1,
                    y: 2,
                    w: 20,
                    h: 10,
                },
                rotated: false,
                trimmed: true,
                source_size: crate::core::types::Size { w: 32, h: 32 },
                source_offset_x: 5,
                source_offset_y: 5,
            }],
            animations: vec![AtlasAnimationInfo {
                name: "run".to_string(),
                frames: vec!["run_000".to_string()],
                duration: 100.0,
                fps: 10.0,
            }],
            scale: 1,
            hash: "abc".to_string(),
            generated: vec!["atlas.png".to_string(), "atlas.json".to_string()],
        }
    }

    #[test]
    fn page_manifest_names() {
        assert_eq!(page_manifest_name("atlas.json", 0), "atlas.json");
        assert_eq!(page_manifest_name("atlas.json", 2), "atlas-3.json");
        assert_eq!(page_manifest_name("atlas", 1), "atlas-2");
    }

    #[test]
    fn writes_one_spritesheet_per_page_with_javascript_number_formatting() {
        let options = parse_options(&Map::new()).expect("defaults");
        let files = build(&result(), &options);
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].file, "atlas-2.json");
        let text = files[0].contents.as_bytes();
        let text = String::from_utf8(text.to_vec()).expect("utf8");
        assert!(
            text.starts_with("{\n  \"frames\": {\n    \"ui/button\": {\n"),
            "{text}"
        );
        assert!(
            text.contains("\"fps\": 10\n"),
            "integral fps prints without a fraction: {text}"
        );
        assert!(
            text.contains("\"related_multi_packs\": [\n      \"atlas-2.json\"\n    ]"),
            "{text}"
        );
        assert!(text.ends_with("}\n"));
    }

    #[test]
    fn options_are_validated_with_defaults() {
        assert_eq!(
            parse_options(
                &json!({ "format": "pixi", "version": 3 })
                    .as_object()
                    .expect("object")
                    .clone()
            )
            .unwrap_err(),
            ["version: must be at least 5, got 3"]
        );
        let options = parse_options(
            &json!({ "format": "pixi", "file": "sheet.json", "version": 7 })
                .as_object()
                .expect("object")
                .clone(),
        )
        .expect("valid");
        assert_eq!((options.file.as_str(), options.version), ("sheet.json", 7));
        assert!(options.include_animations);
    }
}
