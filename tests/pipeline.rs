//! Tests for behavior the TypeScript implementation could not record.
//!
//! `jtp pack <dir>` without a config used to fail with "No images found": the default output
//! directory equaled the input directory and discovery skipped everything inside it. The Rust port
//! only shadows sources when the output directory is nested inside the input tree, and filters its
//! own generated files by name instead.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use image::RgbaImage;
use just_texture_packer::cli::ui::console::{ConsoleLogger, fake_io};
use just_texture_packer::cli::ui::summary::print_report;
use just_texture_packer::core::logger::{Logger, SilentLogger};
use just_texture_packer::core::pipeline::{
    PackReport, PipelineOptions, RunFlags, pack, run_pipeline,
};
use just_texture_packer::core::types::{Contents, Rect, Size};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn workspace() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "jtp-pipeline-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("workspace");
    dir
}

fn write_png(path: &Path, width: u32, height: u32) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    let image = RgbaImage::from_pixel(width, height, image::Rgba([255, 0, 0, 255]));
    image::DynamicImage::ImageRgba8(image)
        .write_to(
            &mut std::io::BufWriter::new(fs::File::create(path).expect("file")),
            image::ImageFormat::Png,
        )
        .expect("encode");
}

fn run_with(root: &Path, flags: RunFlags) -> PackReport {
    let mut config = just_texture_packer::config::schema::default_config();
    config.output.dir = ".".to_string();
    run_pipeline(
        PipelineOptions {
            root_dir: root.to_path_buf(),
            base_dir: root.to_path_buf(),
            config,
            config_path: None,
        },
        flags,
        &ConsoleLogger::stdio(),
    )
    .expect("pipeline")
}

fn run(root: &Path) -> PackReport {
    run_with(root, RunFlags::default())
}

#[test]
fn packs_into_the_input_root_without_a_config_and_stays_idempotent() {
    let root = workspace();
    write_png(&root.join("a.png"), 8, 8);
    write_png(&root.join("b.png"), 6, 10);

    let first = run(&root);
    assert_eq!(first.frames, 2);
    assert_eq!(first.written, ["atlas.png", "atlas.json"]);
    assert!(root.join("atlas.png").is_file());
    assert!(root.join("atlas.json").is_file());

    // The second run must not ingest its own atlas.
    let second = run(&root);
    assert_eq!(second.frames, 2);
    assert_eq!(second.hash, first.hash);
    assert_eq!(second.warnings, Vec::<String>::new());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn check_mode_is_quiet_about_fresh_artifacts_until_they_are_stale() {
    let root = workspace();
    write_png(&root.join("a.png"), 8, 8);

    let fresh = run_with(
        &root,
        RunFlags {
            check: true,
            ..RunFlags::default()
        },
    );
    assert_eq!(
        fresh.check.as_ref().expect("check").differences,
        ["atlas.png: missing", "atlas.json: missing"]
    );

    run(&root);
    let (console, _, _) = fake_io(false);
    let report = run_with(
        &root,
        RunFlags {
            check: true,
            ..RunFlags::default()
        },
    );
    print_report(&report, &console, &root);
    assert!(report.check.as_ref().expect("check").ok);
    let _ = fs::remove_dir_all(root);
}

/// A tiny logger for assertions about what a run reported.
#[derive(Clone, Default)]
struct Captured(Arc<std::sync::Mutex<String>>);

impl Captured {
    fn text(&self) -> String {
        self.0.lock().expect("log").clone()
    }
}

impl Logger for Captured {
    fn debug(&self, message: &str) {
        self.0
            .lock()
            .expect("log")
            .push_str(&format!("debug {message}\n"));
    }
    fn info(&self, message: &str) {
        self.0
            .lock()
            .expect("log")
            .push_str(&format!("info {message}\n"));
    }
    fn warn(&self, message: &str) {
        self.0
            .lock()
            .expect("log")
            .push_str(&format!("warning {message}\n"));
    }
    fn error(&self, message: &str, _hint: Option<&str>) {
        self.0
            .lock()
            .expect("log")
            .push_str(&format!("error {message}\n"));
    }
    fn output(&self, message: &str) {
        self.0
            .lock()
            .expect("log")
            .push_str(&format!("output {message}\n"));
    }
    fn progress(&self, _done: usize, _total: usize, _label: &str) {}
}

#[test]
fn crop_none_warns_and_the_report_goes_to_stderr() {
    let root = workspace();
    write_png(&root.join("a.png"), 8, 8);
    let captured = Captured::default();
    let mut config = just_texture_packer::config::schema::default_config();
    config.output.dir = ".".to_string();
    config.crop.mode = just_texture_packer::config::schema::CropMode::None;

    let report = run_pipeline(
        PipelineOptions {
            root_dir: root.clone(),
            base_dir: root.clone(),
            config,
            config_path: None,
        },
        RunFlags::default(),
        &captured,
    )
    .expect("pipeline");
    assert_eq!(
        report.warnings,
        ["crop.mode = none: transparent borders are kept"]
    );
    assert!(captured.text().contains("info input"));
    assert!(captured.text().contains("info output"));
    let _ = fs::remove_dir_all(root);
}

/// A workspace holding the input folder `main`, the folder `shared` and the file `logo.png`.
fn inputs_workspace() -> (PathBuf, PipelineOptions) {
    let root = workspace();
    write_png(&root.join("main/ui/button.png"), 8, 8);
    write_png(&root.join("shared/ui/panel.png"), 6, 6);
    write_png(&root.join("shared/notes.txt"), 6, 6);
    write_png(&root.join("logo.png"), 4, 10);
    let mut config = just_texture_packer::config::schema::default_config();
    config.output.dir = "out".to_string();
    config.inputs = vec!["shared".to_string(), "logo.png".to_string()];
    let options = PipelineOptions {
        root_dir: root.join("main"),
        base_dir: root.clone(),
        config,
        config_path: None,
    };
    (root, options)
}

#[test]
fn inputs_pack_folders_and_files_next_to_the_input_folder() {
    let (root, options) = inputs_workspace();
    let packed = pack(&options, true, &SilentLogger).expect("pack");
    let frames = &packed.frames;

    assert_eq!(
        frames
            .iter()
            .map(|frame| frame.name.as_str())
            .collect::<Vec<_>>(),
        ["logo", "ui/button", "ui/panel"]
    );
    assert_eq!(
        frames.iter().map(|frame| frame.input).collect::<Vec<_>>(),
        [2, 0, 1]
    );
    assert_eq!(
        frames
            .iter()
            .map(|frame| frame.source.as_str())
            .collect::<Vec<_>>(),
        ["logo.png", "ui/button.png", "ui/panel.png"]
    );
    assert_eq!(
        packed
            .sources
            .iter()
            .map(|source| (source.input, source.rel.as_str()))
            .collect::<Vec<_>>(),
        [(0, "ui/button.png"), (1, "ui/panel.png"), (2, "logo.png")],
        "a file given by itself is packed whatever the patterns say"
    );
    assert_eq!(packed.inputs[1].label, "shared");
    assert!(packed.inputs[2].single_file);
    assert_eq!((packed.sprites, packed.animations), (3, 0));

    let page = &packed.pages[0];
    assert_eq!(
        page.rgba.len(),
        page.width as usize * page.height as usize * 4
    );
    for frame in frames {
        let Rect { x, y, w, h } = frame.region;
        assert!(
            x + w <= page.width && y + h <= page.height,
            "{} at {x},{y} {w}x{h}",
            frame.name
        );
        assert_eq!((frame.size.w, frame.size.h), (w, h), "nothing was rotated");
    }
    assert_eq!(frames[0].source_size, Size { w: 4, h: 10 });
    let _ = fs::remove_dir_all(root);
}

#[test]
fn the_in_memory_pack_is_what_run_pipeline_writes() {
    let (root, options) = inputs_workspace();
    let packed = pack(&options, true, &SilentLogger).expect("pack");
    let report = run_pipeline(options, RunFlags::default(), &SilentLogger).expect("write");

    let out = root.join("out");
    assert_eq!(
        fs::read(out.join("atlas.png")).expect("page"),
        packed.pages[0].png
    );
    let Contents::Text(manifest) = &packed.manifests[0].contents else {
        panic!("the manifest is text");
    };
    assert_eq!(
        fs::read_to_string(out.join("atlas.json")).expect("manifest"),
        *manifest
    );
    assert_eq!(report.frames, packed.frames.len());
    assert_eq!(report.pages[0].bytes, packed.pages[0].png.len());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn inputs_are_relative_to_the_config_file() {
    let root = workspace();
    write_png(&root.join("assets/button.png"), 8, 8);
    write_png(&root.join("elsewhere/hero.png"), 8, 8);
    fs::write(
        root.join("assets/packer.config.json"),
        r#"{ "inputs": ["../elsewhere"], "output": { "dir": "out" } }"#,
    )
    .expect("config");

    let output = Command::new(env!("CARGO_BIN_EXE_jtp"))
        .args(["pack", "assets"])
        .current_dir(&root)
        .output()
        .expect("spawn jtp");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let manifest: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(root.join("assets/out/atlas.json")).expect("manifest"),
    )
    .expect("json");
    let mut names: Vec<&str> = manifest["frames"]
        .as_object()
        .expect("frames")
        .keys()
        .map(String::as_str)
        .collect();
    names.sort();
    assert_eq!(names, ["button", "hero"]);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn inputs_name_their_frames_when_two_of_them_collide() {
    let (root, options) = inputs_workspace();
    write_png(&root.join("main/ui/panel.png"), 8, 8);
    let error = match pack(&options, true, &SilentLogger) {
        Ok(_) => panic!("the same path in two inputs is refused"),
        Err(error) => error,
    };
    assert_eq!(
        error.message,
        "Duplicate frame name \"ui/panel\" (ui/panel.png and shared/ui/panel.png)"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_missing_input_is_a_config_error() {
    let root = workspace();
    write_png(&root.join("a.png"), 8, 8);
    let mut config = just_texture_packer::config::schema::default_config();
    config.inputs = vec!["nope".to_string()];
    let error = pack(
        &PipelineOptions {
            root_dir: root.clone(),
            base_dir: root.clone(),
            config,
            config_path: None,
        },
        true,
        &SilentLogger,
    )
    .err()
    .expect("a missing input is refused");
    assert!(error.message.starts_with("Input not found: "), "{error}");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn an_input_inside_the_input_folder_warns_that_it_is_packed_twice() {
    let root = workspace();
    write_png(&root.join("main/a.png"), 8, 8);
    write_png(&root.join("main/sub/b.png"), 8, 8);
    let mut config = just_texture_packer::config::schema::default_config();
    config.inputs = vec!["main/sub".to_string()];
    let packed = pack(
        &PipelineOptions {
            root_dir: root.join("main"),
            base_dir: root.clone(),
            config,
            config_path: None,
        },
        true,
        &SilentLogger,
    )
    .expect("pack");
    assert_eq!(packed.sources.len(), 3);
    assert_eq!(
        packed.warnings,
        [format!(
            "inputs: {} lies inside the input folder and is packed twice",
            root.join("main/sub").display()
        )]
    );
    let _ = fs::remove_dir_all(root);
}
