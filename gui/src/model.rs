//! What the window shows and why: the open folder, the config as the user edits it,
//! the latest pack and the state of the background jobs. Nothing here touches a widget.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use just_texture_packer::config::load::{CONFIG_CANDIDATES, CliOverrides, merge};
use just_texture_packer::config::schema::{Config, default_config_value};
use just_texture_packer::config::validate::validate_config;
use just_texture_packer::core::errors::JtpError;
use just_texture_packer::core::logger::SilentLogger;
use just_texture_packer::core::pipeline::{
    PackReport, Packed, PackedSource, PipelineOptions, RunFlags, pack, run_pipeline,
};
use just_texture_packer::utils::fs::write_file_atomic;
use just_texture_packer::utils::hash::pretty_json;
use just_texture_packer::utils::paths::{is_inside, resolve, resolve_from};

use crate::preview::AtlasView;

/// How long a change has to settle before the preview is packed again.
pub const PREVIEW_DELAY: f64 = 0.2;

pub struct Model {
    pub workspace: Option<Workspace>,
    pub view: AtlasView,
    pub job: Job,
    pub status: Status,
}

impl Default for Model {
    fn default() -> Self {
        Model {
            workspace: None,
            view: AtlasView::default(),
            job: Job::default(),
            status: Status::hint("Drop a folder or image files anywhere in this window"),
        }
    }
}

impl Model {
    pub fn say(
        &mut self,
        kind: StatusKind,
        message: impl Into<String>,
        details: impl Into<String>,
    ) {
        self.status = Status {
            kind,
            message: message.into(),
            details: details.into(),
        };
    }
}

/// The folder the GUI works on.
pub struct Workspace {
    pub root: PathBuf,
    /// The config file that was found, or the one saving creates.
    pub config_path: PathBuf,
    /// Folder the config belongs to: relative paths in the config start there.
    pub base_dir: PathBuf,
    /// The config as the user edits it: the file's own keys, not the defaults.
    pub raw: Map<String, Value>,
    /// `raw` as it was last loaded or saved.
    pub saved: Map<String, Value>,
    /// The defaults under `raw`: what the packer runs with.
    pub merged: Value,
    /// `merged` once it validates; else every problem, as `path: message`.
    pub config: Result<Config, Vec<String>>,
    /// Why the config file could not be read; the defaults stand in meanwhile.
    pub config_error: Option<String>,
    pub packed: Option<Packed>,
    pub pack_error: Option<JtpError>,
    /// File selected in the tree.
    pub selected: Option<PackedSource>,
}

impl Workspace {
    pub fn open(root: &Path) -> Workspace {
        let root = resolve(root);
        let config_path = CONFIG_CANDIDATES
            .iter()
            .map(|name| root.join(name))
            .find(|path| path.is_file())
            .unwrap_or_else(|| root.join(CONFIG_CANDIDATES[0]));
        let base_dir = config_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.clone());
        let (raw, config_error) = read_config(&config_path);
        let mut workspace = Workspace {
            root,
            base_dir,
            config_path,
            saved: raw.clone(),
            raw,
            merged: Value::Null,
            config: Err(Vec::new()),
            config_error,
            packed: None,
            pack_error: None,
            selected: None,
        };
        workspace.revalidate();
        workspace
    }

    fn revalidate(&mut self) {
        self.merged = merge(
            default_config_value(),
            self.raw.clone(),
            &CliOverrides::default(),
        );
        self.config = validate_config(&self.merged);
    }

    /// The config has changes that `jtp pack` would not see yet.
    pub fn is_dirty(&self) -> bool {
        self.raw != self.saved
    }

    /// A value as the packer uses it: what the user wrote, else the default.
    pub fn value(&self, path: &[&str]) -> &Value {
        self.merged
            .pointer(&format!("/{}", path.join("/")))
            .unwrap_or(&NULL)
    }

    /// Writes a value into the edited config, creating what it needs on the way.
    pub fn set(&mut self, path: &[&str], value: Value) {
        let mut root = Value::Object(std::mem::take(&mut self.raw));
        *slot(&mut root, path).expect("a slot") = value;
        self.raw = into_object(root);
        self.revalidate();
    }

    /// Forgets a value, so the default is used again. A list entry leaves its list.
    pub fn remove(&mut self, path: &[&str]) {
        let mut root = Value::Object(std::mem::take(&mut self.raw));
        let Some((key, parents)) = path.split_last() else {
            return;
        };
        if let Some(parent) = slot(&mut root, parents) {
            match parent {
                Value::Array(items) => {
                    if let Ok(index) = key.parse::<usize>()
                        && index < items.len()
                    {
                        items.remove(index);
                    }
                }
                Value::Object(map) => {
                    map.remove(*key);
                }
                _ => {}
            }
        }
        self.raw = into_object(root);
        self.revalidate();
    }

    /// A list option as the packer uses it.
    pub fn list(&self, path: &[&str]) -> Vec<String> {
        strings(self.value(path))
    }

    /// Writes a list option. An empty list leaves the config, as `jtp init` writes one.
    pub fn set_list(&mut self, path: &[&str], items: &[String]) {
        if items.is_empty() {
            self.remove(path);
        } else {
            self.set(path, json_strings(items));
        }
    }

    /// The folders and files packed next to the open folder, as the config names them.
    pub fn inputs(&self) -> Vec<String> {
        self.list(&["inputs"])
    }

    /// What the preview and `Pack` run with; `None` while the config does not validate.
    pub fn options(&self) -> Option<PipelineOptions> {
        Some(PipelineOptions {
            root_dir: self.root.clone(),
            base_dir: self.base_dir.clone(),
            config: self.config.clone().ok()?,
            config_path: Some(self.config_path.clone()),
        })
    }

    /// The roots of the tree: the open folder, then every input with its entry in the config.
    pub fn tree_roots(&self) -> Vec<(PathBuf, String)> {
        let mut roots = vec![(self.root.clone(), String::new())];
        roots.extend(self.inputs().into_iter().map(|entry| {
            let path = resolve_from(&self.base_dir, Path::new(&entry));
            (path, entry)
        }));
        roots
    }

    pub fn add_input(&mut self, path: &Path) -> InputOutcome {
        let path = resolve(path);
        if path == self.root || is_inside(&self.root, &path) {
            return InputOutcome::Inside;
        }
        let mut inputs = self.inputs();
        if inputs
            .iter()
            .any(|entry| resolve_from(&self.base_dir, Path::new(entry)) == path)
        {
            return InputOutcome::Known;
        }
        inputs.push(entry_for(&self.base_dir, &path));
        self.set_list(&["inputs"], &inputs);
        InputOutcome::Added
    }

    /// An option of the pixi manifest, which is written from the first option on.
    pub fn set_pixi(&mut self, key: &str, value: Value) {
        let mut spec = self
            .value(&["manifests", "0"])
            .as_object()
            .cloned()
            .unwrap_or_default();
        spec.insert("format".to_string(), Value::String("pixi".to_string()));
        spec.insert(key.to_string(), value);
        self.set(&["manifests"], Value::Array(vec![Value::Object(spec)]));
    }

    pub fn set_manifest_written(&mut self, written: bool) {
        self.set(
            &["manifests"],
            if written {
                serde_json::json!([{ "format": "pixi" }])
            } else {
                Value::Array(Vec::new())
            },
        );
    }

    /// Writes the edited config into its file. `jtp pack` reads that file, so `Pack`
    /// saves first.
    pub fn save(&mut self) -> Result<(), String> {
        if let Some(error) = &self.config_error {
            // Writing would replace a file that was never read.
            return Err(format!("{error}. Fix it, then open the folder again."));
        }
        let text = format!("{}\n", pretty_json(&Value::Object(self.raw.clone())));
        write_file_atomic(&self.config_path, text.as_bytes()).map_err(|error| error.message)?;
        self.saved = self.raw.clone();
        self.config_error = None;
        Ok(())
    }

    /// The frames a file of an input puts on the atlas: its sprite, or the animation a
    /// numbered file belongs to.
    pub fn frames_of(&self, source: &PackedSource) -> Vec<usize> {
        let Some(packed) = &self.packed else {
            return Vec::new();
        };
        let stem = source
            .rel
            .rsplit_once('.')
            .map_or(source.rel.as_str(), |(stem, _)| stem);
        packed
            .frames
            .iter()
            .enumerate()
            .filter(|(_, frame)| {
                frame.input == source.input
                    && (frame.source == source.rel
                        || (frame.animation.is_some() && numbered(stem, &frame.source)))
            })
            .map(|(index, _)| index)
            .collect()
    }
}

/// Whether a file is a frame of the animation whose frames share `shared`: that path,
/// then a separator at most and the number of the frame.
fn numbered(stem: &str, shared: &str) -> bool {
    stem.strip_prefix(shared).is_some_and(|rest| {
        let digits = rest.strip_prefix(['-', '_', ' ', '.']).unwrap_or(rest);
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum InputOutcome {
    Added,
    /// Already part of the open folder.
    Inside,
    Known,
}

fn read_config(path: &Path) -> (Map<String, Value>, Option<String>) {
    if !path.is_file() {
        return (Map::new(), None);
    }
    let read = std::fs::read_to_string(path)
        .map_err(|error| error.to_string())
        .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|error| error.to_string()));
    match read {
        Ok(Value::Object(raw)) => (raw, None),
        Ok(_) => (
            Map::new(),
            Some(format!("{} is not a JSON object", path.display())),
        ),
        Err(error) => (
            Map::new(),
            Some(format!("Cannot read {}: {error}", path.display())),
        ),
    }
}

static NULL: Value = Value::Null;

fn into_object(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

/// The value at `path`, with the objects and arrays on the way made as they are needed.
fn slot<'a>(root: &'a mut Value, path: &[&str]) -> Option<&'a mut Value> {
    let mut node = root;
    for (depth, key) in path.iter().enumerate() {
        let list = path
            .get(depth + 1)
            .is_some_and(|next| next.parse::<usize>().is_ok());
        node = child(node, key, list)?;
    }
    Some(node)
}

fn child<'a>(node: &'a mut Value, key: &str, list: bool) -> Option<&'a mut Value> {
    if let Ok(index) = key.parse::<usize>()
        && let Value::Array(items) = node
    {
        items.resize(items.len().max(index + 1), Value::Null);
        return Some(&mut items[index]);
    }
    if !node.is_object() {
        *node = if list {
            Value::Array(Vec::new())
        } else {
            Value::Object(Map::new())
        };
    }
    Some(
        node.as_object_mut()
            .expect("just made an object")
            .entry(key.to_string())
            .or_insert_with(|| {
                if list {
                    Value::Array(Vec::new())
                } else {
                    Value::Object(Map::new())
                }
            }),
    )
}

pub fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn json_strings(items: &[String]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|item| Value::String(item.clone()))
            .collect(),
    )
}

/// How the config names a path: relative to the config file when it can.
fn entry_for(base_dir: &Path, path: &Path) -> String {
    match pathdiff::diff_paths(path, base_dir) {
        Some(relative) => relative
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/"),
        None => path.to_string_lossy().into_owned(),
    }
}

/// What a background run of the packer is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// Pack in memory for the preview.
    Preview,
    /// Write the atlas and the manifests.
    Write,
}

pub enum TaskResult {
    Preview {
        packed: Box<Packed>,
        elapsed: Duration,
    },
    Written(Box<PackReport>),
    Failed(JtpError),
}

/// Runs a task on a worker thread and hands its result to `deliver` on the UI thread.
pub fn run_job(
    options: PipelineOptions,
    task: Task,
    deliver: impl FnOnce(Task, TaskResult) + Send + 'static,
) {
    crate::ffi::spawn(move || {
        let result = match task {
            Task::Preview => {
                let started = Instant::now();
                pack(&options, true, &SilentLogger).map_or_else(TaskResult::Failed, |packed| {
                    TaskResult::Preview {
                        packed: Box::new(packed),
                        elapsed: started.elapsed(),
                    }
                })
            }
            Task::Write => run_pipeline(options, RunFlags::default(), &SilentLogger)
                .map_or_else(TaskResult::Failed, |report| {
                    TaskResult::Written(Box::new(report))
                }),
        };
        crate::ffi::post(move || deliver(task, result));
    });
}

#[derive(Default)]
pub struct Job {
    /// Bumped by every request; a result that comes back with another number is stale.
    pub generation: u64,
    pub running: Option<Task>,
    /// What runs once the running job is done.
    pub wanted: Option<Task>,
    /// A preview is waiting for its delay.
    pub timer: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusKind {
    #[default]
    Hint,
    Busy,
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub kind: StatusKind,
    pub message: String,
    pub details: String,
}

impl Status {
    pub fn hint(message: impl Into<String>) -> Status {
        Status {
            kind: StatusKind::Hint,
            message: message.into(),
            details: String::new(),
        }
    }
}
