//! The application: the window, its widgets and everything they do.
//!
//! The widgets hold no state of their own. A callback changes the [`Model`] and calls
//! [`refresh`], which pushes the model into the widgets; while it does, their callbacks
//! stay quiet ([`handle`]).

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use raven::Rid;
use serde_json::Value;

use just_texture_packer::config::schema::starter_config_value;
use just_texture_packer::core::pipeline::Packed;
use just_texture_packer::utils::fs::write_file_atomic;
use just_texture_packer::utils::hash::pretty_json;
use just_texture_packer::utils::paths::{is_inside, resolve};

use crate::ffi::{self, Color};
use crate::form::Form;
use crate::layout;
use crate::model::{Job, Model, PREVIEW_DELAY, Selected, StatusKind, Task, TaskResult, Workspace};
use crate::preview::AtlasView;
use crate::tree::Tree;

const LAST_WORKSPACE: &str = "workspace";

/// Every widget the code talks to, by the name it has in the layout.
struct Ui {
    window: Rid,
    views: Rid,
    workspace: Rid,
    tree: Rid,
    preview: Rid,
    page_label: Rid,
    page_file: Rid,
    show_frames: Rid,
    zoom_label: Rid,
    status_kind: Rid,
    status_message: Rid,
    status_details: Rid,
    /// The context menu of the tree, built once.
    tree_menu: Rid,
}

pub struct State {
    ui: &'static Ui,
    model: Model,
    form: Form,
    tree: Tree,
}

impl State {
    pub fn window(&self) -> Rid {
        self.ui.window
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// The zoom of the page, in percent.
    pub fn zoom_percent(&self) -> u32 {
        let packed = self
            .model
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.packed.as_ref());
        self.model.view.zoom_percent(packed)
    }

    /// The middle of a frame of the shown page, in the coordinates of the window.
    pub fn frame_center(&self, frame: usize) -> Option<[f32; 2]> {
        let workspace = self.model.workspace.as_ref()?;
        let packed = workspace.packed.as_ref()?;
        let frame = packed.frames.get(frame)?;
        let [x, y, ..] = ffi::widget_rect(self.ui.preview);
        let [fx, fy] = self.model.view.frame_center(frame, packed)?;
        Some([x + fx, y + fy])
    }
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static SHOWING: Cell<bool> = const { Cell::new(false) };
}

pub struct App;

/// What the command line asks for.
pub struct Options {
    /// Save the window as a PNG and exit.
    pub snapshot: Option<PathBuf>,
    /// The folder to open; the one open last, when missing.
    pub folder: Option<PathBuf>,
}

impl Options {
    /// `args` are the command line arguments without the program name. `Err` is the exit code.
    pub fn parse(args: Vec<OsString>) -> Result<Options, i32> {
        let mut options = Options {
            snapshot: None,
            folder: None,
        };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--snapshot") => options.snapshot = args.next().map(PathBuf::from),
                Some("--version") | Some("-V") => {
                    println!(
                        "jtp-gui (just-texture-packer {})",
                        just_texture_packer::core::pipeline::PACKER_VERSION
                    );
                    return Err(0);
                }
                Some(other) if other.starts_with('-') => {
                    eprintln!("unknown option {other}");
                    return Err(2);
                }
                _ => options.folder = Some(PathBuf::from(arg)),
            }
        }
        Ok(options)
    }
}

/// The window with the application in it. Whoever holds it draws its frames.
pub struct Session {
    ui: &'static Ui,
    options: Options,
}

impl App {
    /// Makes the window; `None` when the layout was refused.
    pub fn open(options: Options) -> Option<Session> {
        let xml = layout::window_xml();
        let window = raven::window_from_xml(&xml);
        if window == raven::R_INVALID_ID {
            return None;
        }
        let ui: &'static mut Ui = Box::leak(Box::new(Ui::find(window)));
        ui.tree_menu = tree_menu();
        let form = Form::build(find(window, "config.form"));
        let state = State {
            ui,
            model: Model::default(),
            form,
            tree: Tree::default(),
        };
        STATE.with(|cell| *cell.borrow_mut() = Some(state));
        let ui: &'static Ui = ui;
        wire(ui);

        if let Some(folder) = options.folder.clone().or_else(last_workspace) {
            with(|state| open(state, folder));
        }
        Some(Session { ui, options })
    }
}

impl Session {
    /// The window of the application.
    pub fn window(&self) -> Rid {
        self.ui.window
    }

    /// Draws one frame.
    pub fn frame(&self) {
        unsafe { raven::Rdraw_frame() };
    }

    /// Draws until no job runs and no preview is waiting; `false` when that took longer
    /// than `timeout`.
    pub fn settle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while busy() {
            self.frame();
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // The frames the changes of the last job still need.
        for _ in 0..3 {
            self.frame();
        }
        true
    }

    /// Saves the window as a PNG.
    pub fn snapshot(&self, path: &Path) -> Result<(i32, i32), String> {
        ffi::capture_png(self.ui.window, path)
    }

    /// Runs until the window is closed; the exit code.
    pub fn run(self) -> i32 {
        if let Some(path) = &self.options.snapshot {
            if !self.settle(Duration::from_secs(30)) {
                eprintln!("jtp-gui: the pack did not finish in time");
            }
            return match self.snapshot(path) {
                Ok((width, height)) => {
                    eprintln!("snapshot {width}x{height} → {}", path.display());
                    0
                }
                Err(error) => {
                    eprintln!("jtp-gui: {error}");
                    1
                }
            };
        }
        while unsafe { raven::Rwait_frame(-1.0) } != 0 {}
        unsafe { raven::Rget_exit_code() }
    }
}

fn busy() -> bool {
    with(|state| state.model.job.running.is_some() || state.model.job.timer)
}

/// The state of the application, for a test that drives the window.
pub fn inspect<R>(read: impl FnOnce(&State) -> R) -> Option<R> {
    STATE.with(|state| state.borrow().as_ref().map(read))
}

impl Ui {
    fn find(window: Rid) -> Ui {
        Ui {
            window,
            views: find(window, "views"),
            workspace: find(window, "workspace.label"),
            tree: find(window, "tree"),
            preview: find(window, "preview"),
            page_label: find(window, "page.label"),
            page_file: find(window, "page.file"),
            show_frames: find(window, "frames.show"),
            zoom_label: find(window, "zoom.label"),
            status_kind: find(window, "status.kind"),
            status_message: find(window, "status.message"),
            status_details: find(window, "status.details"),
            tree_menu: raven::R_INVALID_ID,
        }
    }
}

fn find(window: Rid, name: &str) -> Rid {
    let name = raven::cstr(name);
    unsafe { raven::Rwidget_find(window, name.as_ptr()) }
}

fn last_workspace() -> Option<PathBuf> {
    let (key, fallback) = (raven::cstr(LAST_WORKSPACE), raven::cstr(""));
    let path = unsafe { raven::text(raven::Rstate_get_string(key.as_ptr(), fallback.as_ptr())) };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// What a callback of a widget does: nothing while the widgets are being brought in
/// line with the model, so that a value pushed into a control is not reported as an edit.
fn handle(change: impl FnOnce(&mut State)) {
    if !SHOWING.with(Cell::get) {
        with(change);
    }
}

fn with<R>(change: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        change(state.as_mut().expect("a handler runs inside another one"))
    })
}

fn wire(ui: &'static Ui) {
    // Which view and which folders are open is the application's to say, every time.
    ffi::remember_never(ui.views);
    ffi::remember_never(ui.tree);
    ffi::on_drop(ui.window, |drop| {
        if !drop.paths.is_empty() {
            handle(|state| dropped(state, &drop.paths, [drop.x, drop.y]));
        }
        drop.inside
    });
    ffi::on_close_requested(ui.window, close_requested);
    ffi::on_event(ui.preview, |event| {
        handle(|state| {
            let used = {
                let Model {
                    view, workspace, ..
                } = &mut state.model;
                let hovered = view.hover;
                let changed = view.event(event, preview_of(workspace.as_ref()));
                if view.hover != hovered
                    && let Some(frame) = view.hover
                {
                    request_peek(state, frame);
                }
                changed
            };
            // One look per click: the event that follows a click is not one, and it
            // must not clear what the click did.
            if let Some(click) = state.model.view.pending_click.take() {
                let target = click.and_then(|frame| {
                    state
                        .model
                        .workspace
                        .as_ref()
                        .and_then(|workspace| workspace.packed.as_ref())
                        .and_then(|packed| packed.frames.get(frame))
                        .map(|packed_frame| (packed_frame.file.clone(), frame))
                });
                match target {
                    // The tree points at the row of the frame's file, nothing folds open.
                    Some((file, frame)) => {
                        if let Some(rel) = state.tree.point_at(state.ui.tree, &file)
                            && let Some(workspace) = &mut state.model.workspace
                        {
                            workspace.selected = vec![Selected {
                                rel,
                                frame: Some(frame),
                            }];
                        }
                        ffi::invalidate(state.ui.preview);
                    }
                    // A click on the empty page lets the selection go.
                    None => {
                        state.tree.clear_point(state.ui.tree);
                        if let Some(workspace) = &mut state.model.workspace {
                            workspace.selected = Vec::new();
                        }
                        ffi::invalidate(state.ui.preview);
                    }
                }
            }
            if used {
                ffi::invalidate(state.ui.preview);
            }
        });
        true
    });
    ffi::on_paint(ui.preview, |painter, width, height| {
        with(|state| {
            let Model {
                view,
                workspace,
                job,
                ..
            } = &mut state.model;
            let (packed, selected, note) = preview_parts(workspace.as_ref(), job);
            // The zoom of a page that fits is known only once the view has its size.
            let zoom = view.zoom_percent(packed);
            view.paint(painter, width, height, packed, &selected, &note);
            ffi::label_set_text(state.ui.zoom_label, &format!("{zoom}%"));
        });
    });
    ffi::on_tree_selection(ui.tree, |_item| {
        handle(|state| {
            let selected = state
                .tree
                .selected_rels(state.ui.tree)
                .into_iter()
                .map(|rel| Selected { rel, frame: None })
                .collect();
            if let Some(workspace) = &mut state.model.workspace {
                workspace.selected = selected;
            }
            ffi::invalidate(state.ui.preview);
        })
    });
    ffi::on_tree_context(ui.tree, |item, at| {
        handle(|state| {
            let selected = state.tree.selected(item);
            if let (Some(workspace), Some(rel)) = (&mut state.model.workspace, selected) {
                workspace.selected = vec![Selected { rel, frame: None }];
            }
            ffi::menu_open(state.ui.tree_menu, state.ui.window, at);
        })
    });
    ffi::on_checked(ui.show_frames, |shown| {
        handle(|state| {
            state.model.view.show_frames = shown;
            ffi::invalidate(state.ui.preview);
        })
    });
    raven::action_bind("workspace.open", |_, _| choose_folder());
    raven::action_bind("tree.new_folder", |_, _| begin_new_folder());
    raven::action_bind("tree.rename", |_, _| begin_rename());
    raven::action_bind("tree.duplicate", |_, _| with(tree_duplicate));
    raven::action_bind("tree.copy", |_, _| with(tree_copy));
    raven::action_bind("tree.paste", |_, _| with(tree_paste));
    raven::action_bind("tree.delete", |_, _| begin_delete());
    raven::action_bind("config.save", |_, _| {
        handle(|state| {
            let _ = save_config(state);
        })
    });
    raven::action_bind("pack.run", |_, _| handle(pack_to_disk));
    raven::action_bind("page.prev", |_, _| handle(|state| turn_page(state, -1)));
    raven::action_bind("page.next", |_, _| handle(|state| turn_page(state, 1)));
    raven::action_bind("preview.zoom_in", |_, _| {
        handle(|state| zoom_view(state, Zoom::In))
    });
    raven::action_bind("preview.zoom_out", |_, _| {
        handle(|state| zoom_view(state, Zoom::Out))
    });
    raven::action_bind("preview.fit", |_, _| {
        handle(|state| zoom_view(state, Zoom::Fit))
    });

    // A click on what is said at the bottom puts it on the clipboard.
    for label in [ui.status_kind, ui.status_message, ui.status_details] {
        ffi::on_event(label, |event| {
            if event.type_ == raven::R_EVENT_MOUSE_UP {
                handle(copy_status);
            }
            false
        });
    }
}

fn copy_status(state: &mut State) {
    let status = &state.model.status;
    if status.message.is_empty() {
        return;
    }
    let mut text = status.message.clone();
    if !status.details.is_empty() {
        text.push('\n');
        text.push_str(&status.details);
    }
    ffi::copy_to_clipboard(&text);
}

// ---------------------------------------------------------------------------
//  The open folder
// ---------------------------------------------------------------------------

/// The folder picker. A dialog runs the frames of the application while it waits, so
/// nothing is borrowed across it.
fn choose_folder() {
    let (window, start) = with(|state| (state.ui.window, start_folder(state)));
    if let Some(folder) = ffi::pick_folder(window, "Open a folder", &start)
        && settle_unsaved()
    {
        with(|state| open(state, folder));
    }
}

/// Where a dialog starts: the open folder, else the home of the user.
fn start_folder(state: &State) -> PathBuf {
    state
        .model
        .workspace
        .as_ref()
        .map(|workspace| workspace.root.clone())
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Asks what to do with unsaved changes before the folder changes or the window closes.
/// `false` when the user backed out.
fn settle_unsaved() -> bool {
    let (window, dirty) = with(|state| {
        (
            state.ui.window,
            state
                .model
                .workspace
                .as_ref()
                .is_some_and(Workspace::is_dirty),
        )
    });
    if !dirty {
        return true;
    }
    let (title, text) = (
        raven::cstr("Save changes"),
        raven::cstr("The config has changes that are not saved yet. Save them?"),
    );
    match unsafe {
        raven::Rmessage_box(
            window,
            title.as_ptr(),
            text.as_ptr(),
            raven::R_MESSAGE_YES_NO_CANCEL,
        )
    } {
        raven::R_MESSAGE_RESULT_CANCEL => false,
        raven::R_MESSAGE_RESULT_YES => with(save_config).is_ok(),
        _ => true,
    }
}

fn close_requested() -> bool {
    settle_unsaved()
}

// ---------------------------------------------------------------------------
//  What a row of the tree can become: the context menu and its shortcuts
// ---------------------------------------------------------------------------

/// The context menu of the tree: what a row of the sources can do. The shortcuts it
/// shows are its own: they wait until no widget has taken the key for itself, so copy
/// and paste inside a text field of the config stay the text field's.
fn tree_menu() -> Rid {
    let primary: u32 = if cfg!(target_os = "macos") {
        raven::R_MOD_SUPER as u32
    } else {
        raven::R_MOD_CTRL as u32
    };
    let menu = ffi::menu_create();
    let new_folder = ffi::menu_item(menu, "New Folder");
    let rename = ffi::menu_item(menu, "Rename…");
    let duplicate = ffi::menu_item(menu, "Duplicate");
    ffi::menu_separator(menu);
    let copy = ffi::menu_item(menu, "Copy");
    let paste = ffi::menu_item(menu, "Paste");
    ffi::menu_separator(menu);
    let delete = ffi::menu_item(menu, "Delete");
    ffi::menu_item_shortcut(new_folder, raven::R_KEY_N, primary);
    ffi::menu_item_shortcut(rename, raven::R_KEY_F2, 0);
    ffi::menu_item_shortcut(duplicate, raven::R_KEY_D, primary);
    ffi::menu_item_shortcut(copy, raven::R_KEY_C, primary);
    ffi::menu_item_shortcut(paste, raven::R_KEY_V, primary);
    ffi::menu_item_shortcut(delete, raven::R_KEY_BACKSPACE, primary);
    ffi::on_menu_item(new_folder, begin_new_folder);
    ffi::on_menu_item(rename, begin_rename);
    ffi::on_menu_item(duplicate, || with(tree_duplicate));
    ffi::on_menu_item(copy, || with(tree_copy));
    ffi::on_menu_item(paste, || with(tree_paste));
    ffi::on_menu_item(delete, begin_delete);
    menu
}

fn selected_rel(state: &State) -> Option<String> {
    state
        .model
        .workspace
        .as_ref()?
        .selected
        .first()
        .map(|selected| selected.rel.clone())
}

fn selected_path(state: &State) -> Option<PathBuf> {
    let rel = selected_rel(state)?;
    let root = state.model.workspace.as_ref()?.root.clone();
    Some(if rel.is_empty() { root } else { root.join(rel) })
}

/// The rel of the folder a new entry lands in: the selected folder, the folder of the
/// selected file, the root otherwise.
fn target_folder(state: &State) -> String {
    let Some(rel) = selected_rel(state) else {
        return String::new();
    };
    if rel.is_empty() {
        return String::new();
    }
    let is_dir = state
        .tree
        .entries
        .iter()
        .any(|entry| entry.is_dir && entry.rel == rel);
    if is_dir {
        rel
    } else {
        rel.rsplit_once('/')
            .map(|(parent, _)| parent.to_string())
            .unwrap_or_default()
    }
}

fn say_hint(state: &mut State, message: &str) {
    state.model.say(StatusKind::Hint, message, "");
    refresh(state);
}

fn tree_copy(state: &mut State) {
    let Some(source) = selected_path(state) else {
        say_hint(state, "Select a file or a folder in the tree first");
        return;
    };
    let name = file_name(&source);
    state.model.clipboard = Some(source);
    state.model.say(
        StatusKind::Info,
        format!("Copied {name}"),
        "Paste it into a folder of the tree",
    );
    refresh(state);
}

fn tree_paste(state: &mut State) {
    if state.model.workspace.is_none() {
        say_hint(state, "Open a folder first");
        return;
    }
    let Some(source) = state.model.clipboard.clone() else {
        say_hint(state, "Nothing is copied yet: Copy something first");
        return;
    };
    let target = target_folder(state);
    let root = state
        .model
        .workspace
        .as_ref()
        .expect("checked above")
        .root
        .clone();
    let place = if target.is_empty() {
        "the folder".to_string()
    } else {
        target.clone()
    };
    match copy_into(&root, &target, &source) {
        Ok(count) => {
            state.tree = Tree::default();
            if let Some(workspace) = &mut state.model.workspace {
                workspace.selected = Vec::new();
            }
            state.model.say(
                StatusKind::Info,
                format!("Pasted {} into {place}", file_name(&source)),
                format!("{count} file(s)"),
            );
        }
        Err(error) => state.model.say(StatusKind::Error, "Cannot paste", error),
    }
    schedule(state, 0.0);
    refresh(state);
}

fn tree_duplicate(state: &mut State) {
    let Some(rel) = selected_rel(state) else {
        say_hint(state, "Select a file or a folder in the tree first");
        return;
    };
    if rel.is_empty() {
        say_hint(state, "The root folder is the workspace itself");
        return;
    }
    let root = state
        .model
        .workspace
        .as_ref()
        .expect("a selection needs a folder")
        .root
        .clone();
    let abs = root.join(&rel);
    let parent = rel
        .rsplit_once('/')
        .map(|(parent, _)| parent.to_string())
        .unwrap_or_default();
    let name = file_name(&abs);
    let copy_name = |attempt: usize| -> String {
        match (name.rsplit_once('.'), abs.is_dir()) {
            (Some((stem, extension)), false) if attempt == 1 => {
                format!("{stem} copy.{extension}")
            }
            (Some((stem, extension)), false) => format!("{stem} copy {attempt}.{extension}"),
            _ if attempt == 1 => format!("{name} copy"),
            _ => format!("{name} copy {attempt}"),
        }
    };
    let landed = if parent.is_empty() {
        root.join(&name)
    } else {
        root.join(&parent).join(&name)
    };
    let copy = (1..)
        .map(|attempt| {
            let rel = if parent.is_empty() {
                copy_name(attempt)
            } else {
                format!("{parent}/{}", copy_name(attempt))
            };
            let dest = root.join(&rel);
            (rel, dest)
        })
        .find(|(_, dest)| !dest.exists())
        .ok_or_else(|| "No free name for the copy".to_string())
        .and_then(|(rel, dest)| {
            if abs.is_dir() {
                copy_into(&root, &parent, &abs)?;
                std::fs::rename(&landed, &dest).map_err(|error| error.to_string())?;
            } else {
                std::fs::copy(&abs, &dest).map_err(|error| error.to_string())?;
            }
            Ok(rel)
        });
    match copy {
        Ok(rel) => {
            state.tree = Tree::default();
            if let Some(workspace) = &mut state.model.workspace {
                workspace.selected = vec![Selected { rel, frame: None }];
            }
            state
                .model
                .say(StatusKind::Info, format!("Duplicated {name}"), "");
        }
        Err(error) => state
            .model
            .say(StatusKind::Error, "Cannot duplicate", error),
    }
    schedule(state, 0.0);
    refresh(state);
}

/// Rename starts with a dialog: the dialog waits for the user, so nothing is borrowed
/// across it.
fn begin_rename() {
    let target = with(|state| {
        let workspace = state.model.workspace.as_ref()?;
        let rel = selected_rel(state)?;
        if rel.is_empty() {
            return None;
        }
        Some((state.ui.window, workspace.root.clone(), rel))
    });
    let Some((window, root, rel)) = target else {
        with(|state| say_hint(state, "Select a file or a folder in the tree first"));
        return;
    };
    let name = file_name(&root.join(&rel));
    let Some(new_name) = ffi::dialog_input(window, &format!("Rename {name}"), &name) else {
        return;
    };
    if new_name.contains('/') {
        with(|state| say_hint(state, "A name has no slashes in it"));
        return;
    }
    with(|state| apply_rename(state, root, rel, new_name));
}

fn apply_rename(state: &mut State, root: PathBuf, rel: String, new_name: String) {
    let parent = rel.rsplit_once('/').map(|(parent, _)| parent.to_string());
    let source = root.join(&rel);
    let dest = match &parent {
        Some(parent) => root.join(parent).join(&new_name),
        None => root.join(&new_name),
    };
    if dest == source {
        return; // accepted as it was
    }
    if dest.exists() {
        state.model.say(
            StatusKind::Error,
            "Cannot rename",
            format!("{} is there already", dest.display()),
        );
        refresh(state);
        return;
    }
    match std::fs::rename(&source, &dest) {
        Ok(()) => {
            state.tree = Tree::default();
            if let Some(workspace) = &mut state.model.workspace {
                workspace.selected = vec![Selected {
                    rel: match &parent {
                        Some(parent) => format!("{parent}/{new_name}"),
                        None => new_name.clone(),
                    },
                    frame: None,
                }];
            }
            state
                .model
                .say(StatusKind::Info, format!("Renamed to {new_name}"), "");
        }
        Err(error) => state
            .model
            .say(StatusKind::Error, "Cannot rename", error.to_string()),
    }
    schedule(state, 0.0);
    refresh(state);
}

/// Delete asks first: it takes a file or a whole folder away.
fn begin_delete() {
    let target = with(|state| {
        let workspace = state.model.workspace.as_ref()?;
        let rel = selected_rel(state)?;
        if rel.is_empty() {
            return None;
        }
        Some((state.ui.window, workspace.root.clone(), rel))
    });
    let Some((window, root, rel)) = target else {
        with(|state| say_hint(state, "Select a file or a folder in the tree first"));
        return;
    };
    let abs = root.join(&rel);
    let name = file_name(&abs);
    let (title, text) = if abs.is_dir() {
        (
            raven::cstr("Delete the folder"),
            raven::cstr(&format!("{name} and everything inside it go away. Delete?")),
        )
    } else {
        (
            raven::cstr("Delete the file"),
            raven::cstr(&format!("{name} goes away. Delete?")),
        )
    };
    let answer = unsafe {
        raven::Rmessage_box(
            window,
            title.as_ptr(),
            text.as_ptr(),
            raven::R_MESSAGE_YES_NO,
        )
    };
    if answer != raven::R_MESSAGE_RESULT_YES {
        return;
    }
    with(|state| apply_delete(state, root, rel));
}

fn apply_delete(state: &mut State, root: PathBuf, rel: String) {
    let abs = root.join(&rel);
    let result = if abs.is_dir() {
        std::fs::remove_dir_all(&abs)
    } else {
        std::fs::remove_file(&abs)
    };
    match result {
        Ok(()) => {
            state.tree = Tree::default();
            if let Some(workspace) = &mut state.model.workspace {
                workspace.selected = Vec::new();
            }
            if state.model.clipboard.as_deref() == Some(abs.as_path()) {
                state.model.clipboard = None;
            }
            state
                .model
                .say(StatusKind::Info, format!("Deleted {}", file_name(&abs)), "");
        }
        Err(error) => state
            .model
            .say(StatusKind::Error, "Cannot delete", error.to_string()),
    }
    schedule(state, 0.0);
    refresh(state);
}

/// A new folder goes into the selected folder, the folder of the selected file, the
/// root otherwise; the name comes from a dialog.
fn begin_new_folder() {
    let target = with(|state| {
        let workspace = state.model.workspace.as_ref()?;
        Some((
            state.ui.window,
            workspace.root.clone(),
            target_folder(state),
        ))
    });
    let Some((window, root, base)) = target else {
        with(|state| say_hint(state, "Open a folder first"));
        return;
    };
    let Some(name) = ffi::dialog_input(window, "New folder", "New Folder") else {
        return;
    };
    if name.contains('/') {
        with(|state| say_hint(state, "A name has no slashes in it"));
        return;
    }
    with(|state| apply_new_folder(state, root, base, name));
}

fn apply_new_folder(state: &mut State, root: PathBuf, base: String, name: String) {
    let dir = if base.is_empty() {
        root.join(&name)
    } else {
        root.join(&base).join(&name)
    };
    if dir.exists() {
        state.model.say(
            StatusKind::Error,
            "Cannot create the folder",
            format!("{} is there already", dir.display()),
        );
        refresh(state);
        return;
    }
    match std::fs::create_dir_all(&dir) {
        Ok(()) => {
            state.tree = Tree::default();
            if let Some(workspace) = &mut state.model.workspace {
                workspace.selected = vec![Selected {
                    rel: if base.is_empty() {
                        name.clone()
                    } else {
                        format!("{base}/{name}")
                    },
                    frame: None,
                }];
            }
            state
                .model
                .say(StatusKind::Info, format!("Created {}", file_name(&dir)), "");
        }
        Err(error) => state.model.say(
            StatusKind::Error,
            "Cannot create the folder",
            error.to_string(),
        ),
    }
    schedule(state, 0.0);
    refresh(state);
}

fn open(state: &mut State, folder: PathBuf) {
    let folder = resolve(&folder);
    if !folder.is_dir() {
        let name = folder.display().to_string();
        state
            .model
            .say(StatusKind::Error, format!("Not a folder: {name}"), "");
        return;
    }
    let (key, value) = (
        raven::cstr(LAST_WORKSPACE),
        raven::cstr(&folder.to_string_lossy()),
    );
    unsafe { raven::Rstate_set_string(key.as_ptr(), value.as_ptr()) };
    // A pack of the folder that was open before is not shown.
    state.model.job.generation += 1;
    state.model.view.forget();
    let workspace = Workspace::open(&folder);
    if let Some(error) = &workspace.config_error {
        state.model.say(
            StatusKind::Error,
            "The config file was not read",
            error.clone(),
        );
    }
    // A folder without a config is offered one. The dialog waits for the user and eats
    // the frames while it does, so it goes before anything is scheduled: a pack timer
    // registered ahead of it would be lost inside it.
    let no_config = !workspace.config_path.is_file();
    state.model.workspace = Some(workspace);
    state.tree = Tree::default();
    if no_config {
        state.model.config_offer = true;
        ffi::after(0.0, offer_starter_config);
    } else {
        schedule(state, 0.0);
    }
    refresh(state);
}

/// Offers to create the starter config for the folder that opened without one, and
/// starts the preview of whatever the folder ends up with.
fn offer_starter_config() {
    let Some((window, path)) = with(|state| {
        let offered = state.model.config_offer;
        state.model.config_offer = false;
        state
            .model
            .workspace
            .as_ref()
            .map(|workspace| (state.ui.window, workspace.config_path.clone()))
            .filter(|_| offered)
    }) else {
        return;
    };
    let answer = if path.is_file() {
        // It came into being meanwhile; the defaults it brings still want a pack.
        raven::R_MESSAGE_RESULT_NO
    } else {
        let folder = path
            .parent()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let (title, text) = (
            raven::cstr("No packer config"),
            raven::cstr(&format!(
                "{folder} has no packer config file. Create one with the defaults?"
            )),
        );
        unsafe {
            raven::Rmessage_box(
                window,
                title.as_ptr(),
                text.as_ptr(),
                raven::R_MESSAGE_YES_NO,
            )
        }
    };
    with(|state| {
        if answer == raven::R_MESSAGE_RESULT_YES {
            create_starter_config(state);
        } else {
            schedule(state, 0.0);
            refresh(state);
        }
    });
}

/// Writes the starter config and opens the folder on it again.
fn create_starter_config(state: &mut State) {
    let Some(workspace) = state.model.workspace.as_ref() else {
        return;
    };
    let (path, root) = (workspace.config_path.clone(), workspace.root.clone());
    let starter = format!("{}\n", pretty_json(&starter_config_value())).into_bytes();
    match write_file_atomic(&path, &starter) {
        Ok(()) => {
            state.model.workspace = Some(Workspace::open(&root));
            state.model.say(
                StatusKind::Info,
                format!("Created {}", file_name(&path)),
                "",
            );
            schedule(state, 0.0);
        }
        Err(error) => state
            .model
            .say(StatusKind::Error, "Cannot create the config", error.message),
    }
    refresh(state);
}

/// Makes sure the source image of the hovered frame is on hand for its card.
fn request_peek(state: &State, frame: usize) {
    let Some((root, source)) = state.model.workspace.as_ref().and_then(|workspace| {
        workspace
            .packed
            .as_ref()
            .and_then(|packed| packed.frames.get(frame))
            .map(|frame| (workspace.root.clone(), frame.source.clone()))
    }) else {
        return;
    };
    if state.model.view.peeked(&source) {
        return;
    }
    crate::model::decode_peek(root, source, |path, width, height, data| {
        with(|state| {
            state.model.view.set_peek(path, width, height, &data);
            ffi::invalidate(state.ui.preview);
        });
    });
}

fn save_config(state: &mut State) -> Result<(), String> {
    let saved = state
        .model
        .workspace
        .as_mut()
        .ok_or("No folder is open")?
        .save();
    let name = state
        .model
        .workspace
        .as_ref()
        .map(|workspace| file_name(&workspace.config_path))
        .unwrap_or_default();
    match &saved {
        Ok(()) => state
            .model
            .say(StatusKind::Info, format!("Saved {name}"), ""),
        Err(error) => state
            .model
            .say(StatusKind::Error, "Cannot save the config", error.clone()),
    }
    refresh(state);
    saved
}

// ---------------------------------------------------------------------------
//  What lands on the window
// ---------------------------------------------------------------------------

fn dropped(state: &mut State, paths: &[String], at: [f32; 2]) {
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let Some(first) = paths.first().cloned() else {
        return;
    };
    // Without a workspace a lone folder becomes it; files open the folder they are in.
    if state.model.workspace.is_none() {
        let folder = if paths.len() == 1 && first.is_dir() {
            first.clone()
        } else {
            first
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| first.clone())
        };
        open(state, folder);
    }
    let Some(workspace) = state.model.workspace.as_ref() else {
        return; // the folder was refused
    };
    let root = workspace.root.clone();
    // Where the drop lands: a folder of the tree under the pointer, else the folder itself.
    let target = state.tree.folder_at(state.ui.tree, at);
    let mut copied = 0usize;
    let mut names = Vec::new();
    let mut notes = Vec::new();
    for path in &paths {
        let name = file_name(path);
        if path == &root || is_inside(&root, path) {
            continue; // already part of the open folder
        }
        match copy_into(&root, &target, path) {
            Ok(count) => {
                copied += count;
                names.push(name);
            }
            Err(note) => notes.push(note),
        }
    }
    if copied > 0 {
        // The tree and the preview follow what landed.
        state.tree = Tree::default();
        if let Some(workspace) = &mut state.model.workspace {
            workspace.selected = Vec::new();
        }
        let place = if target.is_empty() {
            "the folder".to_string()
        } else {
            target
        };
        let what = if names.len() == 1 {
            names[0].clone()
        } else {
            format!("{} item(s)", names.len())
        };
        notes.insert(0, format!("Copied {what} into {place} · {copied} file(s)"));
    }
    if !notes.is_empty() {
        // What landed is said with the result of the pack it starts.
        state.model.note = Some(notes.join(" · "));
    }
    schedule(state, 0.0);
    refresh(state);
}

/// Copies a dropped folder or file into `target` inside the open folder. Folders merge,
/// files overwrite, hidden entries stay out; the number of files copied comes back.
fn copy_into(root: &Path, target: &str, path: &Path) -> Result<usize, String> {
    let name = file_name(path);
    let inside = if target.is_empty() {
        name.clone()
    } else {
        format!("{target}/{name}")
    };
    let dest = root.join(&inside);
    if path.is_dir() {
        if dest.is_file() {
            return Err(format!("{inside} is a file already"));
        }
        if is_inside(path, &dest) {
            return Err(format!("cannot copy {name} into itself"));
        }
        std::fs::create_dir_all(&dest)
            .map_err(|error| format!("Cannot create {inside}: {error}"))?;
        let read = std::fs::read_dir(path)
            .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
        let mut count = 0;
        for entry in read.flatten() {
            let child = entry.file_name().to_string_lossy().into_owned();
            if child.starts_with('.') {
                continue;
            }
            count += copy_into(root, &inside, &entry.path())?;
        }
        Ok(count)
    } else {
        if !is_image(path) {
            return Err(format!("{name} is not an image"));
        }
        std::fs::copy(path, &dest).map_err(|error| format!("Cannot copy {name}: {error}"))?;
        Ok(1)
    }
}

fn is_image(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        ["png", "jpg", "jpeg", "webp", "gif"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

// ---------------------------------------------------------------------------
//  Edits from the config form
// ---------------------------------------------------------------------------

pub fn edit(path: &'static [&'static str], value: Value) {
    handle(|state| {
        let Some(workspace) = &mut state.model.workspace else {
            return;
        };
        match path {
            ["manifests", _, option] => workspace.set_pixi(option, value),
            _ => workspace.set(path, value),
        }
        changed(state);
    });
}

pub fn set_manifest_written(written: bool) {
    handle(|state| {
        if let Some(workspace) = &mut state.model.workspace {
            workspace.set_manifest_written(written);
        }
        changed(state);
    });
}

pub fn set_list_item(path: &'static [&'static str], index: usize, text: &str) {
    handle(|state| {
        let Some(workspace) = &mut state.model.workspace else {
            return;
        };
        let mut items = workspace.list(path);
        if index < items.len() {
            items[index] = text.to_string();
        } else {
            items.push(text.to_string());
        }
        workspace.set_list(path, &items);
        changed(state);
    });
}

pub fn remove_list_item(path: &'static [&'static str], index: usize) {
    handle(|state| {
        let Some(workspace) = &mut state.model.workspace else {
            return;
        };
        let mut items = workspace.list(path);
        if index < items.len() {
            items.remove(index);
        }
        workspace.set_list(path, &items);
        changed(state);
    });
}

pub fn add_list_item(path: &'static [&'static str]) {
    handle(|state| {
        let Some(workspace) = &mut state.model.workspace else {
            return;
        };
        let mut items = workspace.list(path);
        items.push(String::new());
        workspace.set_list(path, &items);
        changed(state);
    });
}

/// The config changed: the preview follows once the change has settled, and the file is
/// written as it is now, so `jtp pack` always sees what the window shows.
fn changed(state: &mut State) {
    schedule(state, PREVIEW_DELAY);
    if let Some(Err(error)) = state.model.workspace.as_mut().map(Workspace::save) {
        state
            .model
            .say(StatusKind::Error, "Cannot save the config", error);
    }
    refresh(state);
}

// ---------------------------------------------------------------------------
//  Packing
// ---------------------------------------------------------------------------

fn pack_to_disk(state: &mut State) {
    if state.model.workspace.is_none() {
        state
            .model
            .say(StatusKind::Warning, "Open a folder first", "");
        refresh(state);
        return;
    }
    if save_config(state).is_err() {
        return;
    }
    start(state, Task::Write);
    refresh(state);
}

/// Asks for a preview; `delay` lets the edits of a moment count as one.
fn schedule(state: &mut State, delay: f64) {
    state.model.job.wanted = Some(Task::Preview);
    if !state.model.job.timer {
        state.model.job.timer = true;
        ffi::after(delay, || {
            with(|state| {
                state.model.job.timer = false;
                start(state, Task::Preview);
            })
        });
    }
}

fn start(state: &mut State, task: Task) {
    if state.model.job.running.is_some() {
        // One job at a time: this one follows the running one.
        state.model.job.wanted = Some(task);
        return;
    }
    state.model.job.wanted = None;
    let workspace = state.model.workspace.as_ref();
    let Some(options) = workspace.and_then(Workspace::options) else {
        // Nothing is open, or the config does not validate. The first problem is said
        // here, every one under its field in the form; the last preview stays.
        if let Some(issue) = workspace
            .and_then(|workspace| workspace.config.as_ref().err())
            .and_then(|issues| issues.first())
        {
            let mut details = issue.clone();
            if let Some(note) = state.model.note.take() {
                details = format!("{note} · {issue}");
            }
            state
                .model
                .say(StatusKind::Error, "Invalid configuration", details);
        }
        return;
    };
    state.model.job.generation += 1;
    let generation = state.model.job.generation;
    state.model.job.running = Some(task);
    let busy = match task {
        Task::Preview => "Packing…",
        Task::Write => "Packing and writing…",
    };
    state.model.say(StatusKind::Busy, busy, "");
    crate::model::run_job(options, task, move |task, result| {
        with(|state| finished(state, generation, task, result))
    });
}

fn finished(state: &mut State, generation: u64, task: Task, result: TaskResult) {
    state.model.job.running = None;
    let note = state.model.note.take();
    if generation == state.model.job.generation {
        match result {
            TaskResult::Preview { packed, elapsed } => show_preview(state, *packed, elapsed),
            TaskResult::Written(report) => {
                let message = format!(
                    "Packed {} frame(s) → {}",
                    report.frames,
                    report.out_dir.display()
                );
                if report.warnings.is_empty() {
                    let details = format!(
                        "wrote {} file(s) in {} ms",
                        report.written.len(),
                        report.duration_ms
                    );
                    state.model.say(StatusKind::Info, message, details);
                } else {
                    state
                        .model
                        .say(StatusKind::Warning, message, report.warnings.join(" · "));
                }
            }
            TaskResult::Failed(error) => {
                if task == Task::Preview
                    && let Some(workspace) = &mut state.model.workspace
                {
                    workspace.pack_error = Some(error.clone());
                }
                let hint = error.hint.clone().unwrap_or_default();
                state.model.say(StatusKind::Error, error.message, hint);
            }
        }
    }
    if let Some(note) = note {
        let status = &mut state.model.status;
        status.details = if status.details.is_empty() {
            note
        } else {
            format!("{note} · {}", status.details)
        };
    }
    if let Some(next) = state.model.job.wanted {
        start(state, next);
    }
    refresh(state);
}

fn show_preview(state: &mut State, packed: Packed, elapsed: Duration) {
    let summary = format!(
        "{} sprite(s) · {} animation(s) · {} frame(s) · {} page(s) · {} ms",
        packed.sprites,
        packed.animations,
        packed.frames.len(),
        packed.pages.len(),
        elapsed.as_millis()
    );
    let atlas_bytes: u64 = packed.pages.iter().map(|page| page.png.len() as u64).sum();
    let details = format!(
        "source {} → atlas {}",
        bytes(packed.source_bytes),
        bytes(atlas_bytes)
    );
    let warnings = packed.warnings.clone();
    state.model.view.show(&packed);
    if let Some(workspace) = &mut state.model.workspace {
        workspace.packed = Some(packed);
        workspace.pack_error = None;
    }
    if warnings.is_empty() {
        state.model.say(StatusKind::Info, summary, details);
    } else {
        state
            .model
            .say(StatusKind::Warning, summary, warnings.join(" · "));
    }
}

// ---------------------------------------------------------------------------
//  The model in the widgets
// ---------------------------------------------------------------------------

fn refresh(state: &mut State) {
    SHOWING.with(|showing| showing.set(true));
    show(state);
    SHOWING.with(|showing| showing.set(false));
}

fn show(state: &mut State) {
    let State {
        ui,
        model,
        form,
        tree,
        ..
    } = state;
    let status = model.status.clone();
    ffi::set_switcher(ui.views, usize::from(model.workspace.is_some()));
    if let Some(workspace) = &model.workspace {
        let dirty = if workspace.is_dirty() { " •" } else { "" };
        let name = file_name(&workspace.root);
        ffi::window_set_title(ui.window, &format!("{name}{dirty} — just-texture-packer"));
        ffi::label_set_text(ui.workspace, &workspace.root.to_string_lossy());
        form.show(workspace);
        show_pages(ui, workspace, &model.view);
    } else {
        ffi::window_set_title(ui.window, "just-texture-packer");
        ffi::label_set_text(ui.workspace, "No folder open");
    }
    tree.show(ui.tree, model);
    ffi::label_set_text(ui.status_kind, mark(status.kind));
    ffi::set_text_color(ui.status_kind, color_of(status.kind));
    ffi::label_set_text(ui.status_message, &status.message);
    ffi::label_set_text(ui.status_details, &status.details);
    ffi::invalidate(ui.preview);
}

fn show_pages(ui: &Ui, workspace: &Workspace, view: &AtlasView) {
    let packed = workspace.packed.as_ref();
    let pages = packed.map_or(&[][..], |packed| packed.pages.as_slice());
    let page = view.page.min(pages.len().saturating_sub(1));
    let several = pages.len() > 1;
    let count = if several {
        format!("{} / {}", page + 1, pages.len())
    } else {
        String::new()
    };
    ffi::label_set_text(ui.page_label, &count);
    let file = pages
        .get(page)
        .map(|page| {
            format!(
                "{}   {} × {}   {}",
                page.file,
                page.width,
                page.height,
                bytes(page.png.len() as u64)
            )
        })
        .unwrap_or_default();
    ffi::label_set_text(ui.page_file, &file);
    if ffi::is_checked(ui.show_frames) != view.show_frames {
        ffi::set_checked(ui.show_frames, view.show_frames);
    }
}

#[derive(Clone, Copy)]
enum Zoom {
    In,
    Out,
    Fit,
}
fn zoom_view(state: &mut State, zoom: Zoom) {
    let Model {
        view, workspace, ..
    } = &mut state.model;
    let packed = preview_of(workspace.as_ref());
    match zoom {
        Zoom::In => view.zoom_in(packed),
        Zoom::Out => view.zoom_out(packed),
        Zoom::Fit => view.fit(),
    }
    refresh(state);
}

fn turn_page(state: &mut State, step: i32) {
    let Model {
        view, workspace, ..
    } = &mut state.model;
    if let Some(packed) = preview_of(workspace.as_ref()) {
        let pages = packed.pages.len() as i32;
        view.show_page((view.page as i32 + step).rem_euclid(pages) as usize);
    }
    refresh(state);
}

fn preview_of(workspace: Option<&Workspace>) -> Option<&Packed> {
    workspace.and_then(|workspace| workspace.packed.as_ref())
}

/// What the view shows besides the page: the frames of the selected rows, and the
/// words for when there is no page.
fn preview_parts<'a>(
    workspace: Option<&'a Workspace>,
    job: &Job,
) -> (Option<&'a Packed>, Vec<usize>, Vec<String>) {
    let Some(workspace) = workspace else {
        return (
            None,
            Vec::new(),
            vec!["Drop a folder anywhere in this window".to_string()],
        );
    };
    let packed = workspace.packed.as_ref();
    let selected = workspace.frames_of_selected();
    let note = match (packed, &workspace.pack_error, &job.running) {
        (Some(_), _, _) => Vec::new(),
        (None, Some(error), _) => [&error.message, error.hint.as_deref().unwrap_or("")]
            .into_iter()
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect(),
        (None, None, Some(_)) => vec!["Packing…".to_string()],
        (None, None, None) if workspace.options().is_none() => {
            let mut lines = vec!["Invalid configuration".to_string()];
            lines.extend(
                workspace
                    .config
                    .as_ref()
                    .err()
                    .into_iter()
                    .flatten()
                    .map(|issue| format!("• {issue}")),
            );
            lines
        }
        (None, None, None) => vec!["No images found".to_string()],
    };
    (packed, selected, note)
}

// ---------------------------------------------------------------------------
//  Small things
// ---------------------------------------------------------------------------

fn mark(kind: StatusKind) -> &'static str {
    match kind {
        StatusKind::Hint => "",
        StatusKind::Busy => "…",
        StatusKind::Info => "✓",
        StatusKind::Warning => "!",
        StatusKind::Error => "✗",
    }
}

fn color_of(kind: StatusKind) -> Color {
    let role = match kind {
        StatusKind::Hint => raven::R_COLOR_TEXT_DISABLED,
        StatusKind::Busy => raven::R_COLOR_ACCENT,
        StatusKind::Info => raven::R_COLOR_SUCCESS,
        StatusKind::Warning => raven::R_COLOR_WARNING,
        StatusKind::Error => raven::R_COLOR_DANGER,
    };
    ffi::theme_color(role)
}

fn bytes(count: u64) -> String {
    const KB: f64 = 1024.0;
    let count = count as f64;
    if count < KB {
        format!("{count:.0} B")
    } else if count < KB * KB {
        format!("{:.1} KB", count / KB)
    } else {
        format!("{:.2} MB", count / (KB * KB))
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}
