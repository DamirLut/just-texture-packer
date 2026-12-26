use serde_json::{Map, Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortMode {
    AreaDesc,
    HeightDesc,
    WidthDesc,
    Name,
}

impl SortMode {
    pub const OPTIONS: [&'static str; 4] = ["area-desc", "height-desc", "width-desc", "name"];

    pub fn as_str(self) -> &'static str {
        match self {
            SortMode::AreaDesc => "area-desc",
            SortMode::HeightDesc => "height-desc",
            SortMode::WidthDesc => "width-desc",
            SortMode::Name => "name",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropMode {
    /// Trim fully transparent borders.
    Auto,
    /// Keep frames as they are.
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropAnimations {
    /// One shared rect for all frames, so they stay aligned.
    Union,
    /// A tight crop for every frame.
    PerFrame,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// Output directory, resolved relative to the config file (or the input root).
    pub dir: String,
    /// Base name for atlases: `atlas` -> `atlas.png` / `atlas.json`.
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtlasOptions {
    pub max_width: u32,
    pub max_height: u32,
    /// Round the final page size up to a power of two.
    pub power_of_two: bool,
    /// Transparent gap between sprites, px.
    pub padding: u32,
    /// Duplicated edge pixels around each sprite to avoid bleeding, px.
    pub extrude: u32,
    pub allow_rotation: bool,
    pub sort: SortMode,
    pub max_pages: u32,
    /// Placeholders: `{name}` and `{page}` (`""` for the first page, `-2`, `-3`, …).
    pub page_naming: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CropOptions {
    pub mode: CropMode,
    /// Alpha value (0-255) at or below which a pixel counts as transparent.
    pub threshold: u32,
    pub animations: CropAnimations,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PngEncodeOptions {
    pub compression_level: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodeOptions {
    pub png: PngEncodeOptions,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Naming {
    /// Standalone sprite names. Placeholders: `{path}` `{name}` `{dir}` `{ext}`.
    pub template: String,
    /// Animation frame names. Placeholders: `{name}` `{index}` `{path}` `{dir}`.
    pub frame_template: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimationOptions {
    pub auto: bool,
    /// Multi-frame files (GIF, animated WebP) become animations.
    pub animated_files: bool,
    /// `name_001.png` sequences become animations.
    pub sequences: bool,
    /// Regex with `name` and `index` groups, applied to the file name without extension.
    pub sequence_pattern: String,
    pub min_sequence_length: u32,
    /// Fallback frame duration for formats without timing, ms.
    pub default_frame_duration: f64,
}

/// `format` plus format-specific options, in file order.
pub type ManifestSpec = Map<String, Value>;

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    /// Folders and files packed next to the input folder, each a path relative to the
    /// config file (or absolute); `include` and `exclude` apply to the folders only.
    pub output: Output,
    pub atlas: AtlasOptions,
    pub crop: CropOptions,
    pub encode: EncodeOptions,
    pub naming: Naming,
    pub animations: AnimationOptions,
    pub manifests: Vec<ManifestSpec>,
    pub concurrency: u32,
}

pub const DEFAULT_INCLUDE: [&str; 2] = ["**/*.png", "**/*.{jpg,jpeg,webp,gif}"];
pub const DEFAULT_EXCLUDE: [&str; 2] = ["**/.*/**", "**/.*"];

/// The defaults every config is merged into.
pub fn default_config() -> Config {
    Config {
        include: DEFAULT_INCLUDE
            .iter()
            .map(|pattern| pattern.to_string())
            .collect(),
        exclude: DEFAULT_EXCLUDE
            .iter()
            .map(|pattern| pattern.to_string())
            .collect(),
        output: Output {
            dir: ".".to_string(),
            name: "atlas".to_string(),
        },
        atlas: AtlasOptions {
            max_width: 2048,
            max_height: 2048,
            power_of_two: true,
            padding: 2,
            extrude: 1,
            allow_rotation: false,
            sort: SortMode::AreaDesc,
            max_pages: 32,
            page_naming: "{name}{page}.png".to_string(),
        },
        crop: CropOptions {
            mode: CropMode::Auto,
            threshold: 1,
            animations: CropAnimations::Union,
        },
        encode: EncodeOptions {
            png: PngEncodeOptions {
                compression_level: 9,
            },
        },
        naming: Naming {
            template: "{path}".to_string(),
            frame_template: "{name}_{index:03}".to_string(),
        },
        animations: AnimationOptions {
            auto: true,
            animated_files: true,
            sequences: true,
            sequence_pattern: r"^(?<name>.+?)[-_ .]?(?<index>\d+)$".to_string(),
            min_sequence_length: 2,
            default_frame_duration: 100.0,
        },
        manifests: vec![
            json!({ "format": "pixi" })
                .as_object()
                .expect("object")
                .clone(),
        ],
        concurrency: 8,
    }
}

/// The defaults as config JSON, ready to be merged with a user file.
pub fn default_config_value() -> Value {
    to_value(&default_config())
}

/// The starter config `jtp init` writes: the defaults with an output folder next to the
/// config and a PixiJS manifest.
pub fn starter_config_value() -> Value {
    let mut config = to_value(&default_config());
    let root = config.as_object_mut().expect("config is an object");
    // Empty lists say nothing: they go in when there is something to put in them.
    root.remove("concurrency");
    root.insert(
        "output".to_string(),
        json!({ "dir": "./atlas", "name": "atlas" }),
    );
    root.insert(
        "manifests".to_string(),
        json!([{ "format": "pixi", "version": 8 }]),
    );
    config
}

/// The canonical JSON of a config: schema keys only, the form the input hash is taken over.
pub fn to_value(config: &Config) -> Value {
    let atlas = &config.atlas;
    json!({
        "include": config.include,
        "exclude": config.exclude,
        "output": { "dir": config.output.dir, "name": config.output.name },
        "atlas": {
            "maxWidth": atlas.max_width,
            "maxHeight": atlas.max_height,
            "powerOfTwo": atlas.power_of_two,
            "padding": atlas.padding,
            "extrude": atlas.extrude,
            "allowRotation": atlas.allow_rotation,
            "sort": atlas.sort.as_str(),
            "maxPages": atlas.max_pages,
            "pageNaming": atlas.page_naming,
        },
        "crop": {
            "mode": match config.crop.mode { CropMode::Auto => "auto", CropMode::None => "none" },
            "threshold": config.crop.threshold,
            "animations": match config.crop.animations { CropAnimations::Union => "union", CropAnimations::PerFrame => "per-frame" },
        },
        "encode": {
            "format": "png",
            "png": { "compressionLevel": config.encode.png.compression_level },
        },
        "naming": { "template": config.naming.template, "frameTemplate": config.naming.frame_template },
        "animations": {
            "auto": config.animations.auto,
            "animatedFiles": config.animations.animated_files,
            "sequences": config.animations.sequences,
            "sequencePattern": config.animations.sequence_pattern,
            "minSequenceLength": config.animations.min_sequence_length,
            "defaultFrameDuration": crate::utils::json_number(config.animations.default_frame_duration),
        },
        "manifests": config.manifests.iter().map(|spec| Value::Object(spec.clone())).collect::<Vec<_>>(),
        "concurrency": config.concurrency,
    })
}
