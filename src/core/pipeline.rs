use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use serde_json::{Map, Value, json};

use super::discover::{DiscoverOptions, discover_files};
use super::errors::JtpError;
use super::group::{FrameGroup, GroupKind, PathVars, build_groups, template_vars};
use super::logger::Logger;
use super::types::{
    AtlasAnimationInfo, AtlasFrameEntry, AtlasPageInfo, AtlasResult, Contents, Frame, ManifestFile,
    PlacedFrame, Rect, Size,
};
use crate::config::schema::{self, Config, CropMode};
use crate::formats::{self, Manifest};
use crate::image::codec::{CODEC_ID, encode_png};
use crate::image::compose::compose_page;
use crate::image::decoder::decode_source;
use crate::image::trim::crop_frames;
use crate::pack::maxrects::{
    PackItem, PackSettings, PackUnit, PackedItem, pack_units, sort_by_size,
};
use crate::utils::fs::{
    file_exists, file_size, is_directory, read_bytes, remove_file, write_file_atomic,
};
use crate::utils::hash::{sha256_hex, stable_stringify};
use crate::utils::name::format_template;
use crate::utils::paths::{is_inside, resolve, resolve_from};
use crate::utils::pool::map_limit;

/// Bump when packing or encoding output changes, to invalidate `--check` results.
pub const PACKER_VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct PipelineOptions {
    pub root_dir: PathBuf,
    pub base_dir: PathBuf,
    pub config: Config,
    pub config_path: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunFlags {
    pub dry_run: bool,
    pub check: bool,
    pub clean: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageReport {
    pub file: String,
    pub width: u32,
    pub height: u32,
    pub bytes: usize,
    pub frames: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckReport {
    pub ok: bool,
    pub differences: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackReport {
    pub root_dir: PathBuf,
    pub out_dir: PathBuf,
    pub config_path: Option<PathBuf>,
    pub sprites: usize,
    pub animations: usize,
    pub frames: usize,
    pub pages: Vec<PageReport>,
    pub manifests: Vec<String>,
    pub source_bytes: u64,
    pub atlas_bytes: usize,
    pub hash: String,
    pub duration_ms: u64,
    pub warnings: Vec<String>,
    pub dry_run: bool,
    pub written: Vec<String>,
    /// Files of a previous run that `--clean` deleted.
    pub removed: Vec<String>,
    pub check: Option<CheckReport>,
}

/// A folder, or a single file, that sources are read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputRoot {
    pub path: PathBuf,
    /// Empty for the input folder, else the entry of `inputs` as the config writes it.
    pub label: String,
    /// `path` is one file, packed by itself whatever the patterns say.
    pub single_file: bool,
}

/// One source file of a pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackedSource {
    /// 0 for the input folder, else 1 + the position in `inputs`.
    pub input: usize,
    /// Path inside the input, with `/` separators.
    pub rel: String,
}

/// A page as the packer makes it.
pub struct PackedPage {
    pub index: usize,
    /// File name of the page image, e.g. `atlas.png`.
    pub file: String,
    pub width: u32,
    pub height: u32,
    pub frames: usize,
    /// The page as RGBA8 with straight alpha; empty unless the pack was asked for pixels.
    pub rgba: Vec<u8>,
    /// The page as the PNG file that is written.
    pub png: Vec<u8>,
}

/// One frame of an animation as it lies on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationFrame {
    pub animation: String,
    /// Position of the frame in the animation, from 0.
    pub index: usize,
    /// Frames in the animation.
    pub count: usize,
    /// How long the frame is shown, in ms.
    pub duration: f64,
}

/// A frame on a page, with what a viewer of the atlas needs to point at it.
#[derive(Clone, Debug, PartialEq)]
pub struct PackedFrame {
    /// Manifest key, e.g. `ui/button` or `hero/run_000`.
    pub name: String,
    pub page: usize,
    /// The frame as stored on the page: the region of a rotated frame is wider than tall.
    pub region: Rect,
    pub rotated: bool,
    pub trimmed: bool,
    /// Size of the frame's content, before rotation.
    pub size: Size,
    /// Size of the source image.
    pub source_size: Size,
    /// Where the content sits in the source image.
    pub source_offset: (u32, u32),
    /// The source inside its input: the file of a sprite, the path its frames share for a sequence.
    pub source: String,
    /// The input the source belongs to, as in [`PackedSource::input`].
    pub input: usize,
    pub animation: Option<AnimationFrame>,
}

/// Everything a pack produces, in memory.
pub struct Packed {
    pub root_dir: PathBuf,
    pub out_dir: PathBuf,
    /// The input folder, then every entry of `inputs`.
    pub inputs: Vec<InputRoot>,
    pub sources: Vec<PackedSource>,
    pub pages: Vec<PackedPage>,
    pub frames: Vec<PackedFrame>,
    pub sprites: usize,
    pub animations: usize,
    pub manifests: Vec<ManifestFile>,
    /// File names produced by the whole run (pages + manifests).
    pub generated: Vec<String>,
    pub source_bytes: u64,
    pub hash: String,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Page {
    index: usize,
    width: u32,
    height: u32,
    file: String,
}

struct Image {
    rgba: Vec<u8>,
    png: Vec<u8>,
}

struct UnitWithStats {
    unit: PackUnit,
    name: String,
    width: u32,
    height: u32,
}

/// Packs everything in memory. The pages keep their pixels only when `keep_pixels` is set:
/// a viewer shows them, the CLI writes the PNG of each page and moves on.
pub fn pack(
    options: &PipelineOptions,
    keep_pixels: bool,
    logger: &dyn Logger,
) -> Result<Packed, JtpError> {
    let PipelineOptions {
        root_dir,
        base_dir,
        config,
        config_path: _,
    } = options;
    let root_dir = resolve(root_dir);
    let out_dir = resolve_from(base_dir, Path::new(&config.output.dir));
    let mut warnings = Vec::new();

    if !is_directory(&root_dir) {
        return Err(JtpError::config_with_hint(
            format!("Input directory not found: {}", root_dir.display()),
            "Pass an existing folder: jtp pack ./assets",
        ));
    }

    logger.info(&format!("input  {}", root_dir.display()));
    let inputs = input_roots(&root_dir, base_dir, config, &mut warnings)?;
    for extra in &inputs[1..] {
        logger.info(&format!("input  + {}", extra.path.display()));
    }
    logger.debug(&format!("codec  {CODEC_ID}"));
    logger.info(&format!("output {}", out_dir.display()));
    if config.crop.mode == CropMode::None {
        warnings.push("crop.mode = none: transparent borders are kept".to_string());
    }

    // 1. discover
    let sources = discover_sources(&inputs, config, &out_dir)?;
    if sources.is_empty() {
        return Err(JtpError::config_with_hint(
            format!("No images found in {}", root_dir.display()),
            format!("Include patterns: {}", config.include.join(", ")),
        ));
    }

    // 2. hash the inputs, for determinism and for `--check`
    let mut source_bytes = 0u64;
    let mut hash_parts = Vec::with_capacity(sources.len());
    for source in &sources {
        let abs = source_path(&inputs, source);
        source_bytes += file_size(&abs);
        let bytes = read_bytes(&abs)?;
        hash_parts.push(format!(
            "{}:{}",
            qualified(&inputs, source.input, &source.rel),
            sha256_hex(&[&bytes])
        ));
    }
    hash_parts.sort();
    let hash = sha256_hex(&[
        PACKER_VERSION.as_bytes(),
        stable_stringify(&schema::to_value(config)).as_bytes(),
        hash_parts.concat().as_bytes(),
    ]);

    // 3. decode
    let total = sources.len();
    let decoded = AtomicUsize::new(0);
    let decoded_sources = map_limit(sources.clone(), config.concurrency as usize, |source, _| {
        let decoded_source =
            decode_source(&source_path(&inputs, &source), &source.rel, source.input);
        let done = decoded.fetch_add(1, Ordering::Relaxed) + 1;
        logger.progress(done, total, "decoding");
        decoded_source.map_err(|error| locate(error, &inputs, &source))
    })?;

    // 4. group, crop and name
    let groups = build_groups(decoded_sources, config)?;
    let mut frames: Vec<Frame> = Vec::new();
    let mut animations: Vec<AtlasAnimationInfo> = Vec::new();
    let mut units: Vec<UnitWithStats> = Vec::new();

    for group in groups {
        let FrameGroup {
            kind,
            name,
            source,
            input,
            frames: raw,
            durations,
        } = group;
        let is_animation = kind == GroupKind::Animation;
        let cropped = crop_frames(&raw, &config.crop, is_animation);
        let vars = PathVars::of(&source);

        if !is_animation {
            let Some(cropped_frame) = cropped.into_iter().next() else {
                continue;
            };
            let (width, height) = (cropped_frame.width, cropped_frame.height);
            units.push(UnitWithStats {
                unit: PackUnit {
                    id: format!("sprite:{name}"),
                    items: vec![PackItem {
                        id: name.clone(),
                        w: width,
                        h: height,
                    }],
                },
                name: name.clone(),
                width,
                height,
            });
            frames.push(Frame {
                trimmed: cropped_frame,
                name,
                index: 0,
                animation: None,
                duration: 0.0,
                source,
                input,
            });
            continue;
        }

        let list: Vec<Frame> = cropped
            .into_iter()
            .enumerate()
            .map(|(index, cropped_frame)| {
                let index_text = index.to_string();
                let frame_name = format_template(
                    &config.naming.frame_template,
                    &template_vars(
                        vars.entries(),
                        vec![("name", name.as_str()), ("index", index_text.as_str())],
                    ),
                );
                Frame {
                    trimmed: cropped_frame,
                    name: frame_name,
                    index,
                    animation: Some(name.clone()),
                    duration: durations
                        .get(index)
                        .copied()
                        .unwrap_or(config.animations.default_frame_duration),
                    source: source.clone(),
                    input,
                }
            })
            .collect();

        let duration: f64 = list.iter().map(|frame| frame.duration).sum();
        animations.push(AtlasAnimationInfo {
            name: name.clone(),
            frames: list.iter().map(|frame| frame.name.clone()).collect(),
            duration,
            fps: if duration > 0.0 {
                ((list.len() as f64 / duration) * 1000.0 * 100.0).round() / 100.0
            } else {
                0.0
            },
        });

        let largest = list
            .iter()
            .reduce(|best, frame| {
                if frame_area(frame) > frame_area(best) {
                    frame
                } else {
                    best
                }
            })
            .expect("an animation has at least one frame");
        let items: Vec<(String, u32, u32)> = list
            .iter()
            .map(|frame| {
                (
                    frame.name.clone(),
                    frame.trimmed.width,
                    frame.trimmed.height,
                )
            })
            .collect();
        let items = sort_by_size(
            items,
            config.atlas.sort,
            |item| &item.0,
            |item| (item.1, item.2),
        );
        units.push(UnitWithStats {
            unit: PackUnit {
                id: format!("animation:{name}"),
                items: items
                    .into_iter()
                    .map(|(id, w, h)| PackItem { id, w, h })
                    .collect(),
            },
            name: name.clone(),
            width: largest.trimmed.width,
            height: largest.trimmed.height,
        });

        frames.extend(list);
    }

    assert_unique_names(&frames, &inputs)?;
    if frames.is_empty() {
        return Err(JtpError::config(format!(
            "No frames produced from {total} file(s)"
        )));
    }

    // 5. pack
    let atlas = &config.atlas;
    let sorted_units = sort_by_size(
        units,
        atlas.sort,
        |unit| &unit.name,
        |unit| (unit.width, unit.height),
    );
    let pack_units_input: Vec<PackUnit> = sorted_units.into_iter().map(|unit| unit.unit).collect();
    let packed = pack_units(
        &pack_units_input,
        PackSettings {
            max_width: atlas.max_width,
            max_height: atlas.max_height,
            padding: atlas.padding,
            extrude: atlas.extrude,
            allow_rotation: atlas.allow_rotation,
            max_pages: atlas.max_pages,
        },
    )?;

    let placements: HashMap<&str, &PackedItem> = packed
        .items
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect();
    let placement = |name: &str| {
        placements
            .get(name)
            .copied()
            .ok_or_else(|| JtpError::pack(format!("Internal error: frame {name} was not placed")))
    };

    let pages: Vec<Page> = packed
        .pages
        .iter()
        .enumerate()
        .map(|(index, page)| Page {
            index,
            width: if atlas.power_of_two {
                next_power_of_two(page.w).min(atlas.max_width)
            } else {
                page.w
            },
            height: if atlas.power_of_two {
                next_power_of_two(page.h).min(atlas.max_height)
            } else {
                page.h
            },
            file: format_template(
                &atlas.page_naming,
                &[
                    ("name", config.output.name.as_str()),
                    ("page", page_suffix(index).as_str()),
                ],
            ),
        })
        .collect();

    // 6. compose and encode
    let mut viewer_frames: Vec<PackedFrame> = Vec::with_capacity(frames.len());
    let mut page_frames: HashMap<usize, Vec<PlacedFrame<'_>>> = HashMap::new();
    for frame in &frames {
        let placed = placement(&frame.name)?;
        let region = Rect {
            x: placed.x,
            y: placed.y,
            w: placed.w,
            h: placed.h,
        };
        page_frames
            .entry(placed.page)
            .or_default()
            .push(PlacedFrame {
                frame,
                page: placed.page,
                rect: region,
                rotated: placed.rotated,
            });
        viewer_frames.push(PackedFrame {
            name: frame.name.clone(),
            page: placed.page,
            region,
            rotated: placed.rotated,
            trimmed: frame.trimmed.trimmed,
            size: Size {
                w: frame.trimmed.width,
                h: frame.trimmed.height,
            },
            source_size: Size {
                w: frame.trimmed.source_width,
                h: frame.trimmed.source_height,
            },
            source_offset: (frame.trimmed.offset_x, frame.trimmed.offset_y),
            source: frame.source.clone(),
            input: frame.input,
            animation: frame.animation.as_ref().map(|name| AnimationFrame {
                animation: name.clone(),
                index: frame.index,
                count: animations
                    .iter()
                    .find(|animation| animation.name == *name)
                    .map_or(0, |animation| animation.frames.len()),
                duration: frame.duration,
            }),
        });
    }

    let total_pages = pages.len();
    let encoded = AtomicUsize::new(0);
    let images = map_limit(
        pages.clone(),
        clamp_concurrency(config.concurrency),
        |page, index| {
            let empty = Vec::<PlacedFrame<'_>>::new();
            let placed = page_frames.get(&index).unwrap_or(&empty);
            let rgba = compose_page(page.width, page.height, placed, atlas.extrude);
            let png = encode_png(
                &rgba,
                page.width,
                page.height,
                config.encode.png.compression_level,
            )?;
            let done = encoded.fetch_add(1, Ordering::Relaxed) + 1;
            logger.progress(done, total_pages, "encoding");
            Ok(Image {
                rgba: if keep_pixels { rgba } else { Vec::new() },
                png,
            })
        },
    )?;

    let packed_pages: Vec<PackedPage> = pages
        .iter()
        .zip(images)
        .map(|(page, image)| PackedPage {
            index: page.index,
            file: page.file.clone(),
            width: page.width,
            height: page.height,
            frames: page_frames.get(&page.index).map_or(0, Vec::len),
            rgba: image.rgba,
            png: image.png,
        })
        .collect();

    // 7. manifests: a first pass lists the files, the second one embeds that list
    let mut sorted_animations = animations;
    let animation_count = sorted_animations.len();
    sorted_animations.sort_by(|a, b| a.name.cmp(&b.name));
    let base_result = AtlasResult {
        pages: pages
            .iter()
            .map(|page| AtlasPageInfo {
                index: page.index,
                file: page.file.clone(),
                width: page.width,
                height: page.height,
            })
            .collect(),
        frames: manifest_entries(&viewer_frames),
        animations: sorted_animations,
        scale: 1,
        hash: hash.clone(),
        generated: Vec::new(),
    };
    let manifests: Vec<Manifest> = config
        .manifests
        .iter()
        .map(|spec| formats::load(spec, &config.output.name))
        .collect::<Result<_, _>>()?;
    let page_files: Vec<String> = pages.iter().map(|page| page.file.clone()).collect();
    let draft_files: Vec<String> = manifests
        .iter()
        .flat_map(|manifest| manifest.build(&base_result))
        .map(|file| file.file)
        .collect();
    let generated: Vec<String> = page_files.into_iter().chain(draft_files).collect();
    let manifest_files: Vec<ManifestFile> = manifests
        .iter()
        .flat_map(|manifest| {
            manifest.build(&AtlasResult {
                generated: generated.clone(),
                ..base_result.clone()
            })
        })
        .collect();

    let sprites = viewer_frames
        .iter()
        .filter(|frame| frame.animation.is_none())
        .count();
    Ok(Packed {
        root_dir,
        out_dir,
        inputs,
        sources,
        pages: packed_pages,
        frames: viewer_frames,
        sprites,
        animations: animation_count,
        manifests: manifest_files,
        generated,
        source_bytes,
        hash,
        warnings,
    })
}

/// Packs, then writes the pages and the manifests, compares them with the ones on disk
/// (`--check`), or writes nothing (`--dry-run`).
pub fn run_pipeline(
    options: PipelineOptions,
    flags: RunFlags,
    logger: &dyn Logger,
) -> Result<PackReport, JtpError> {
    let started = Instant::now();
    let config_path = options.config_path.clone();
    let Packed {
        root_dir,
        out_dir,
        pages,
        frames,
        sprites,
        animations,
        manifests,
        generated,
        source_bytes,
        hash,
        mut warnings,
        ..
    } = pack(&options, false, logger)?;
    let page_reports: Vec<PageReport> = pages
        .iter()
        .map(|page| PageReport {
            file: page.file.clone(),
            width: page.width,
            height: page.height,
            bytes: page.png.len(),
            frames: page.frames,
        })
        .collect();

    // 8. write or compare
    let mut written = Vec::new();
    let mut removed = Vec::new();
    let mut check = None;
    let outputs: Vec<ManifestFile> = pages
        .into_iter()
        .map(|page| ManifestFile {
            file: page.file.clone(),
            contents: Contents::Bytes(page.png),
        })
        .chain(manifests.iter().cloned())
        .collect();
    if flags.dry_run {
        logger.info("dry run: nothing written");
    } else if flags.check {
        let mut differences = Vec::new();
        for output in &outputs {
            let abs = out_dir.join(&output.file);
            if !file_exists(&abs) {
                differences.push(format!("{}: missing", output.file));
                continue;
            }
            if read_bytes(&abs)? != output.contents.as_bytes() {
                differences.push(format!("{}: differs", output.file));
            }
        }
        check = Some(CheckReport {
            ok: differences.is_empty(),
            differences,
        });
    } else {
        if flags.clean {
            removed = clean_stale(
                &out_dir,
                manifests.first().map(|file| file.file.as_str()),
                &generated,
                &mut warnings,
            );
        }
        for output in &outputs {
            write_file_atomic(&out_dir.join(&output.file), output.contents.as_bytes())?;
            written.push(output.file.clone());
        }
    }

    let duration_ms = (started.elapsed().as_secs_f64() * 1000.0).round() as u64;
    Ok(PackReport {
        root_dir,
        out_dir,
        config_path,
        sprites,
        animations,
        frames: frames.len(),
        atlas_bytes: page_reports.iter().map(|page| page.bytes).sum(),
        pages: page_reports,
        manifests: manifests.iter().map(|file| file.file.clone()).collect(),
        source_bytes,
        hash,
        duration_ms,
        warnings,
        dry_run: flags.dry_run,
        written,
        removed,
        check,
    })
}

/// The input folder and the entries of `inputs`, in the order they are packed.
fn input_roots(
    root_dir: &Path,
    base_dir: &Path,
    config: &Config,
    warnings: &mut Vec<String>,
) -> Result<Vec<InputRoot>, JtpError> {
    let mut roots = vec![InputRoot {
        path: root_dir.to_path_buf(),
        label: String::new(),
        single_file: false,
    }];
    for entry in &config.inputs {
        let path = resolve_from(base_dir, Path::new(entry));
        if roots.iter().any(|root| root.path == path) {
            continue;
        }
        if !is_directory(&path) && !file_exists(&path) {
            return Err(JtpError::config_with_hint(
                format!("Input not found: {}", path.display()),
                "Check the paths in inputs.",
            ));
        }
        if is_inside(root_dir, &path) {
            warnings.push(format!(
                "inputs: {} lies inside the input folder and is packed twice",
                path.display()
            ));
        }
        roots.push(InputRoot {
            single_file: !is_directory(&path),
            path,
            label: entry.clone(),
        });
    }
    Ok(roots)
}

/// Every source file of every input, each input's files sorted.
fn discover_sources(
    inputs: &[InputRoot],
    config: &Config,
    out_dir: &Path,
) -> Result<Vec<PackedSource>, JtpError> {
    let mut sources = Vec::new();
    for (input, root) in inputs.iter().enumerate() {
        if root.single_file {
            sources.push(PackedSource {
                input,
                rel: file_name(&root.path),
            });
            continue;
        }
        sources.extend(
            discover_files(&DiscoverOptions {
                root_dir: &root.path,
                include: &config.include,
                exclude: &config.exclude,
                output_dir: out_dir,
                output_name: &config.output.name,
            })?
            .into_iter()
            .map(|rel| PackedSource { input, rel }),
        );
    }
    Ok(sources)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn source_path(inputs: &[InputRoot], source: &PackedSource) -> PathBuf {
    let root = &inputs[source.input];
    if root.single_file {
        root.path.clone()
    } else {
        root.path.join(&source.rel)
    }
}

/// A source as the user names it: its path in the input folder, else under its entry of `inputs`.
fn qualified(inputs: &[InputRoot], input: usize, rel: &str) -> String {
    let label = &inputs[input].label;
    if label.is_empty() {
        rel.to_string()
    } else {
        format!("{label}/{rel}")
    }
}

/// Names the input of a source in the message of an error about it.
fn locate(error: JtpError, inputs: &[InputRoot], source: &PackedSource) -> JtpError {
    if inputs[source.input].label.is_empty() {
        return error;
    }
    JtpError {
        message: error.message.replacen(
            &source.rel,
            &qualified(inputs, source.input, &source.rel),
            1,
        ),
        ..error
    }
}

/// What the manifest writers take from the frames.
fn manifest_entries(frames: &[PackedFrame]) -> Vec<AtlasFrameEntry> {
    let mut entries: Vec<AtlasFrameEntry> = frames
        .iter()
        .map(|frame| {
            // TexturePacker/Pixi convention: `w`/`h` are the unrotated sprite size, `rotated: true`
            // means the atlas region is stored rotated 90° clockwise.
            AtlasFrameEntry {
                name: frame.name.clone(),
                page: frame.page,
                frame: Rect {
                    x: frame.region.x,
                    y: frame.region.y,
                    w: frame.size.w,
                    h: frame.size.h,
                },
                rotated: frame.rotated,
                trimmed: frame.trimmed,
                source_size: frame.source_size,
                source_offset_x: frame.source_offset.0,
                source_offset_y: frame.source_offset.1,
            }
        })
        .collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

fn frame_area(frame: &Frame) -> u64 {
    u64::from(frame.trimmed.width) * u64::from(frame.trimmed.height)
}

fn page_suffix(index: usize) -> String {
    if index == 0 {
        String::new()
    } else {
        format!("-{}", index + 1)
    }
}

fn clamp_concurrency(value: u32) -> usize {
    value.clamp(1, 4) as usize
}

/// Round the final page size up to a power of two.
pub fn next_power_of_two(value: u32) -> u32 {
    value.max(1).next_power_of_two()
}

fn assert_unique_names(frames: &[Frame], inputs: &[InputRoot]) -> Result<(), JtpError> {
    let mut seen: HashMap<&str, &Frame> = HashMap::new();
    for frame in frames {
        if let Some(previous) = seen.get(frame.name.as_str()) {
            return Err(JtpError::config_with_hint(
                format!(
                    "Duplicate frame name \"{}\" ({} and {})",
                    frame.name,
                    qualified(inputs, previous.input, &previous.source),
                    qualified(inputs, frame.input, &frame.source)
                ),
                "Adjust naming.template / naming.frameTemplate (animation frames must include {index}).",
            ));
        }
        seen.insert(&frame.name, frame);
    }
    Ok(())
}

/// Deletes what a previous run generated and this one no longer does, returning their names.
fn clean_stale(
    out_dir: &Path,
    manifest_file: Option<&str>,
    generated: &[String],
    warnings: &mut Vec<String>,
) -> Vec<String> {
    let mut removed = Vec::new();
    let Some(manifest_file) = manifest_file else {
        return removed;
    };
    let skipped = format!("Could not read previous {manifest_file}; skipped --clean");
    let manifest_path = out_dir.join(manifest_file);
    if !file_exists(&manifest_path) {
        return removed;
    }
    let Ok(bytes) = std::fs::read(&manifest_path) else {
        warnings.push(skipped);
        return removed;
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        warnings.push(skipped);
        return removed;
    };
    let previous = match value.pointer("/meta/generated") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    for file in &previous {
        if generated.contains(file) {
            continue;
        }
        if remove_file(&out_dir.join(file)).is_err() {
            warnings.push(skipped);
            return removed;
        }
        removed.push(file.clone());
    }
    removed
}

impl PackReport {
    /// The machine-readable report printed by `--json`, in the documented key order.
    pub fn to_json(&self) -> Value {
        let mut report = Map::new();
        report.insert("rootDir".to_string(), path_string(&self.root_dir));
        report.insert("outDir".to_string(), path_string(&self.out_dir));
        report.insert(
            "configPath".to_string(),
            self.config_path
                .as_ref()
                .map_or(Value::Null, |path| path_string(path)),
        );
        report.insert("sprites".to_string(), json!(self.sprites));
        report.insert("animations".to_string(), json!(self.animations));
        report.insert("frames".to_string(), json!(self.frames));
        report.insert(
            "pages".to_string(),
            json!(self.pages.iter().map(|page| {
                json!({ "file": page.file, "width": page.width, "height": page.height, "bytes": page.bytes, "frames": page.frames })
            }).collect::<Vec<_>>()),
        );
        report.insert("manifests".to_string(), json!(self.manifests));
        report.insert("sourceBytes".to_string(), json!(self.source_bytes));
        report.insert("atlasBytes".to_string(), json!(self.atlas_bytes));
        report.insert("hash".to_string(), json!(self.hash));
        report.insert("durationMs".to_string(), json!(self.duration_ms));
        report.insert("warnings".to_string(), json!(self.warnings));
        report.insert("dryRun".to_string(), json!(self.dry_run));
        report.insert("written".to_string(), json!(self.written));
        report.insert("removed".to_string(), json!(self.removed));
        if let Some(check) = &self.check {
            report.insert(
                "check".to_string(),
                json!({ "ok": check.ok, "differences": check.differences }),
            );
        }
        Value::Object(report)
    }
}

fn path_string(path: &Path) -> Value {
    Value::String(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_power_of_two_matches_the_typescript_helper() {
        assert_eq!(next_power_of_two(1), 1);
        assert_eq!(next_power_of_two(33), 64);
        assert_eq!(next_power_of_two(1024), 1024);
    }

    #[test]
    fn report_json_keeps_the_key_order_and_omits_an_absent_check() {
        let report = PackReport {
            root_dir: PathBuf::from("/r"),
            out_dir: PathBuf::from("/r/out"),
            config_path: None,
            sprites: 1,
            animations: 0,
            frames: 1,
            pages: vec![PageReport {
                file: "atlas.png".to_string(),
                width: 4,
                height: 4,
                bytes: 50,
                frames: 1,
            }],
            manifests: vec!["atlas.json".to_string()],
            source_bytes: 10,
            atlas_bytes: 60,
            hash: "h".to_string(),
            duration_ms: 3,
            warnings: Vec::new(),
            dry_run: false,
            written: Vec::new(),
            removed: Vec::new(),
            check: None,
        };
        let text = crate::utils::hash::pretty_json(&report.to_json());
        assert!(text.contains("\"configPath\": null,\n  \"sprites\": 1,\n  \"animations\": 0,\n  \"frames\": 1,\n  \"pages\": ["), "{text}");
        assert!(!text.contains("\"check\""));
    }
}
