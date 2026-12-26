//! Drives the window the way a user would: drops folders and files on it, points at
//! sprites, presses the buttons. Needs a display; where there is none, it says so and
//! leaves.

use std::ffi::c_char;
use std::ffi::c_void;
use std::os::raw::c_int;
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::Duration;

use raven::Rid;
use serde_json::json;

use just_texture_packer::config::load::CONFIG_CANDIDATES;
use just_texture_packer_gui::app;
use just_texture_packer_gui::model::{StatusKind, Workspace};
use just_texture_packer_gui::{App, Options, Session, inspect, isolate_state, start};

/// Where Raven keeps the window state of this run, away from the one of the user.
const STATE_DIR: &str = "jtp-gui-window-test";
/// A folder to save a picture of the window after every step.
const PICTURES: &str = "JTP_GUI_PICTURES";

const SETTLE: Duration = Duration::from_secs(30);

struct Fixture {
    /// The folder the user works in.
    game: PathBuf,
    /// A folder next to it, dropped on the window.
    shared: PathBuf,
    /// A file that is not an image.
    readme: PathBuf,
}

/// A workspace of nine images in three folders, a folder of five more, and a text file.
fn fixture() -> Fixture {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/parity/cases");
    let root = std::env::temp_dir().join("jtp-gui-window");
    let _ = std::fs::remove_dir_all(&root);
    let fixture = Fixture {
        game: root.join("game"),
        shared: root.join("shared"),
        readme: root.join("notes/readme.txt"),
    };
    for folder in [
        fixture.game.join("ui"),
        fixture.game.join("hero"),
        fixture.game.join("crop"),
        fixture.shared.clone(),
        fixture.readme.parent().expect("a folder").to_path_buf(),
    ] {
        std::fs::create_dir_all(&folder).expect("a folder of the fixture");
    }
    let copy = |from: &Path, names: &[&str], to: &Path| {
        for name in names {
            std::fs::copy(from.join(name), to.join(name)).expect("a file of the fixture");
        }
    };
    let blocks = cases.join("pack-multipage-clean/input/assets");
    copy(
        &blocks,
        &["block_00.png", "block_01.png"],
        &fixture.game.join("ui"),
    );
    let hero = cases.join("pack-rotation/input/assets");
    let sprites = [
        "wide.png",
        "portrait.png",
        "tall-a.png",
        "square.png",
        "tall-b.png",
    ];
    copy(&hero, &sprites, &fixture.game.join("hero"));
    copy(&hero, &sprites, &fixture.shared);
    // Trimmed by the packer: their transparent borders go.
    let crop = cases.join("pack-crop/input/assets");
    copy(
        &crop,
        &["ghost.png", "soft.png"],
        &fixture.game.join("crop"),
    );
    std::fs::write(&fixture.readme, "not an image").expect("a text file");
    fixture
}

fn main() {
    // Nothing else runs in the process by now.
    unsafe { isolate_state(STATE_DIR) };
    if !start("jtp-gui") {
        eprintln!("window: skipped, Raven found no display on this machine");
        return;
    }
    let fixture = fixture();
    let session = App::open(Options {
        snapshot: None,
        folder: None,
    })
    .expect("the window");
    session.frame();

    // Until a folder comes, the window says what to do with one.
    assert_eq!(
        inspect(|state| state.model().workspace.is_none()),
        Some(true)
    );

    // A folder dropped anywhere in the window opens it and shows its atlas. It has no
    // config: the window offers to create one, and Enter takes Yes.
    arm_dialog_answer(&session);
    assert_eq!(drop(&session, &[&fixture.game], [600.0, 400.0]), 1);
    assert!(session.settle(SETTLE), "the first pack did not finish");
    let starter = std::fs::read_to_string(fixture.game.join(CONFIG_CANDIDATES[0]))
        .expect("the offered config was created");
    assert!(starter.contains(r#""output""#), "{starter}");
    picture(&session, "01-opened");
    let root = opened(|workspace| std::fs::canonicalize(&workspace.root).expect("the folder"));
    assert_eq!(root, fixture.game.canonicalize().expect("the folder"));
    assert_eq!(files(), 9);
    assert_eq!(
        packed(|packed| (packed.pages.len(), packed.frames.len())),
        Some((1, 9))
    );
    assert!(
        status()
            .1
            .starts_with("7 sprite(s) · 1 animation(s) · 9 frame(s) · 1 page(s) · "),
        "{:?}",
        status()
    );

    // An edit of the config packs again: with a higher threshold, the faint borders go.
    app::edit(&["crop", "threshold"], json!(100));
    assert!(
        session.settle(SETTLE),
        "the pack with the threshold did not finish"
    );
    // The edit is in the file already: every change is saved as it happens.
    let config = std::fs::read_to_string(fixture.game.join(CONFIG_CANDIDATES[0]))
        .expect("the config auto-saved");
    assert!(config.contains(r#""threshold": 100"#), "{config}");
    // Saving by hand says so, whether anything changed or not.
    let primary: u32 = if cfg!(target_os = "macos") {
        raven::R_MOD_SUPER as u32
    } else {
        raven::R_MOD_CTRL as u32
    };
    unsafe { raven::Rwindow_inject_key(session.window(), raven::R_KEY_S, 1, primary) };
    unsafe { raven::Rwindow_inject_key(session.window(), raven::R_KEY_S, 0, primary) };
    session.frame();
    assert_eq!(status().1, format!("Saved {}", CONFIG_CANDIDATES[0]));

    // Pointing at a sprite shows which one it is; a trimmed one, its geometry too.
    let (trimmed, plain) = packed(|packed| {
        (
            packed.frames.iter().position(|frame| frame.trimmed),
            packed.frames.iter().position(|frame| !frame.trimmed),
        )
    })
    .expect("a pack");
    let (trimmed, plain) = (trimmed.expect("a trimmed sprite"), plain.expect("a sprite"));
    hover(&session, point_of(trimmed));
    assert_eq!(hovered(), Some(trimmed));
    picture(&session, "02-hover-trimmed");
    hover(&session, point_of(plain));
    assert_eq!(hovered(), Some(plain));
    picture(&session, "03-hover");
    hover(&session, [4.0, 4.0]);
    assert_eq!(hovered(), None);

    // The wheel zooms around the pointer; a double click fits the page again.
    let fitted = zoom();
    hover(&session, point_of(plain));
    unsafe { raven::Rwindow_inject_mouse_wheel(session.window(), 0.0, 2.0) };
    session.frame();
    assert_ne!(zoom(), fitted, "the wheel did not zoom");
    for pressed in [1, 0, 1, 0] {
        unsafe {
            raven::Rwindow_inject_mouse_button(session.window(), raven::R_MOUSE_LEFT, pressed)
        };
    }
    session.frame();
    assert_eq!(zoom(), fitted, "a double click fits the page");

    // A file picked in the tree is remembered with the frames it puts on the page.
    let (tree_view, item) = inspect(|state| {
        (
            raven::widget_find(state.window(), "tree"),
            state
                .tree()
                .entries
                .iter()
                .find(|entry| !entry.is_dir && entry.rel == "hero/tall-a.png")
                .map(|entry| entry.item),
        )
    })
    .expect("the window");
    click_item(&session, tree_view, item.expect("the file in the tree"));
    let tall_a = packed(|packed| {
        packed
            .frames
            .iter()
            .position(|frame| frame.name == "hero/tall-a")
    })
    .expect("a pack")
    .expect("the sprite");
    assert_eq!(
        opened(|workspace| {
            (
                workspace.selected.clone(),
                workspace.frames_of(workspace.selected.as_ref().expect("a selection")),
            )
        }),
        (Some("hero/tall-a.png".to_string()), vec![tall_a])
    );

    // A numbered file stands for its whole animation.
    let item = inspect(|state| {
        state
            .tree()
            .entries
            .iter()
            .find(|entry| !entry.is_dir && entry.rel == "ui/block_00.png")
            .map(|entry| entry.item)
    })
    .expect("the window")
    .expect("the file in the tree");
    click_item(&session, tree_view, item);
    let animation: Vec<usize> = packed(|packed| {
        packed
            .frames
            .iter()
            .enumerate()
            .filter(|(_, frame)| frame.animation.is_some())
            .map(|(index, _)| index)
            .collect()
    })
    .expect("a pack");
    picture(&session, "04-selected");
    assert_eq!(animation.len(), 2, "{animation:?}");
    assert_eq!(
        opened(|workspace| workspace.frames_of(workspace.selected.as_ref().expect("a selection"))),
        animation
    );

    // A folder of the tree selects every frame inside it; the root row, all of them.
    let item = inspect(|state| {
        state
            .tree()
            .entries
            .iter()
            .find(|entry| entry.is_dir && entry.rel == "hero")
            .map(|entry| entry.item)
    })
    .expect("the window")
    .expect("the hero folder");
    click_item(&session, tree_view, item);
    let (selected, frames) = opened(|workspace| {
        (
            workspace.selected.clone(),
            workspace.frames_of(workspace.selected.as_deref().unwrap_or_default()),
        )
    });
    assert_eq!(selected.as_deref(), Some("hero"));
    assert_eq!(frames.len(), 5, "{frames:?}");
    let sources: Vec<String> = packed(|packed| {
        frames
            .iter()
            .map(|index| packed.frames[*index].source.clone())
            .collect()
    })
    .expect("a pack");
    assert!(
        sources.iter().all(|source| source.starts_with("hero/")),
        "{sources:?}"
    );
    picture(&session, "04b-folder-selected");
    let item = inspect(|state| {
        state
            .tree()
            .entries
            .iter()
            .find(|entry| entry.is_dir && entry.rel.is_empty())
            .map(|entry| entry.item)
    })
    .expect("the window")
    .expect("the root row");
    click_item(&session, tree_view, item);
    let total = packed(|packed| packed.frames.len()).expect("a pack");
    assert_eq!(opened(|workspace| workspace.frames_of("").len()), total);

    // A folder dropped on the window is copied into the open folder, file by file.
    assert_eq!(drop(&session, &[&fixture.shared], [600.0, 400.0]), 1);
    assert!(
        session.settle(SETTLE),
        "the pack of the copy did not finish"
    );
    picture(&session, "05-copied");
    for sprite in ["wide", "portrait", "tall-a", "square", "tall-b"] {
        assert!(
            fixture
                .game
                .join("shared")
                .join(format!("{sprite}.png"))
                .is_file(),
            "{sprite}.png was not copied"
        );
    }
    assert_eq!(files(), 14);
    assert_eq!(packed(|packed| packed.frames.len()), Some(14));
    let (kind, message, details) = status();
    assert_eq!(kind, StatusKind::Info);
    assert!(
        message.starts_with("12 sprite(s) · 1 animation(s) · 14 frame(s)"),
        "{message}"
    );
    assert!(
        details.contains("Copied shared into the folder · 5 file(s)"),
        "{details}"
    );

    // What is not an image is not copied, and said.
    assert_eq!(drop(&session, &[&fixture.readme], [600.0, 400.0]), 1);
    assert!(
        session.settle(SETTLE),
        "the pack after the refusal did not finish"
    );
    assert!(
        status().2.starts_with("readme.txt is not an image"),
        "{:?}",
        status()
    );
    assert_eq!(files(), 14);

    // A drop on a folder of the tree copies into that folder.
    let ui_row = inspect(|state| state.tree().folder_row("ui")).expect("the window");
    let at = row_of(tree_view, ui_row.expect("the ui row"));
    assert_eq!(drop(&session, &[&fixture.shared], at), 1);
    assert!(
        session.settle(SETTLE),
        "the pack of the second copy did not finish"
    );
    picture(&session, "06-copied-into-ui");
    assert!(fixture.game.join("ui/shared/wide.png").is_file());
    assert_eq!(files(), 19);
    assert_eq!(packed(|packed| packed.frames.len()), Some(19));
    assert!(
        status().2.contains("Copied shared into ui · 5 file(s)"),
        "{:?}",
        status()
    );

    // A smaller page makes more pages; the buttons walk through them.
    app::edit(&["atlas", "maxWidth"], json!(80));
    app::edit(&["atlas", "maxHeight"], json!(80));
    app::edit(&["atlas", "powerOfTwo"], json!(false));
    assert!(
        session.settle(SETTLE),
        "the pack on small pages did not finish"
    );
    let pages = packed(|packed| packed.pages.len()).expect("a pack");
    assert!(pages > 1, "{pages} page(s)");
    fire(&session, "page.next");
    assert_eq!(inspect(|state| state.model().view.page), Some(1));
    for _ in 1..pages {
        fire(&session, "page.next");
    }
    assert_eq!(
        inspect(|state| state.model().view.page),
        Some(0),
        "the pages go round"
    );

    // Pack writes what the preview shows, config first.
    fire(&session, "pack.run");
    assert!(session.settle(SETTLE), "writing the atlas did not finish");
    picture(&session, "07-packed");
    let config = std::fs::read_to_string(fixture.game.join(CONFIG_CANDIDATES[0]))
        .expect("the config Pack saved");
    assert!(config.contains(r#""maxWidth": 80"#), "{config}");
    assert!(!config.contains("inputs"), "{config}");
    let written = packed(|packed| packed.generated.clone()).expect("a pack");
    for file in &written {
        // The names in `generated` are the output folder's own: the starter config
        // writes into `atlas/`.
        assert!(
            fixture.game.join("atlas").join(file).is_file(),
            "{file} was not written"
        );
    }
    assert!(
        written.iter().any(|file| file.ends_with("atlas.json")),
        "{written:?}"
    );
    assert!(!opened(Workspace::is_dirty));
    assert_eq!(
        status().1,
        format!(
            "Packed 19 frame(s) → {}",
            fixture.game.join("atlas").display()
        )
    );

    unsafe { raven::Rwindow_close(session.window()) };
    unsafe { raven::Rshutdown() };
    eprintln!("window: ok");
}

/// Arms the next dialog of the window: every tick Enter is pressed into it, which takes
/// the main button (Yes), until the dialog has taken it and the timer goes away.
fn arm_dialog_answer(session: &Session) {
    unsafe extern "C" fn yes(timer: Rid, user_data: *mut c_void) {
        let window = user_data as Rid;
        if unsafe { raven::Rwindow_has_dialog(window) } == 0 {
            return; // no dialog yet: the next tick asks again
        }
        unsafe {
            raven::Rwindow_inject_key(window, raven::R_KEY_ENTER, 1, 0);
            raven::Rwindow_inject_key(window, raven::R_KEY_ENTER, 0, 0);
            raven::Rtimer_destroy(timer);
        }
    }
    unsafe { raven::Rtimer_create(0.1, 1, Some(yes), session.window() as usize as *mut c_void) };
}

/// What the window answers to things dropped at a point of it.
fn drop(session: &Session, paths: &[&Path], at: [f32; 2]) -> i32 {
    let names: Vec<_> = paths
        .iter()
        .map(|path| raven::cstr(&path.to_string_lossy()))
        .collect();
    let pointers: Vec<*const c_char> = names.iter().map(|name| name.as_ptr()).collect();
    unsafe {
        raven::Rwindow_inject_drop(
            session.window(),
            at[0],
            at[1],
            pointers.as_ptr(),
            pointers.len() as c_int,
            ptr::null(),
        )
    }
}

fn hover(session: &Session, at: [f32; 2]) {
    unsafe { raven::Rwindow_inject_mouse_move(session.window(), at[0], at[1]) };
    session.frame();
}

/// Where a row of the tree is, in the coordinates of the window.
fn row_of(tree: Rid, item: Rid) -> [f32; 2] {
    let (mut x, mut y, mut width, mut height) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    unsafe { raven::Rwidget_get_rect(tree, &mut x, &mut y, &mut width, &mut height) };
    (0..height as usize)
        .step_by(4)
        .map(|down| [x + width / 2.0, y + down as f32])
        .find(|[at_x, at_y]| {
            let found = unsafe { raven::Rtree_view_get_item_at(tree, at_x - x, at_y - y) };
            found == item
        })
        .expect("the row of the item")
}

/// Clicks a row of the tree, where the window shows it.
fn click_item(session: &Session, tree: Rid, item: Rid) {
    hover(session, row_of(tree, item));
    for pressed in [1, 0] {
        unsafe {
            raven::Rwindow_inject_mouse_button(session.window(), raven::R_MOUSE_LEFT, pressed)
        };
    }
    session.frame();
}

/// Presses a button of the window by the action it fires.
fn fire(session: &Session, action: &str) {
    let action = raven::cstr(action);
    unsafe { raven::Raction_fire(action.as_ptr(), raven::R_INVALID_ID) };
    session.frame();
}

/// The sprite under the pointer, if any.
fn hovered() -> Option<usize> {
    inspect(|state| state.model().view.hover).expect("the window")
}

fn zoom() -> u32 {
    inspect(|state| state.zoom_percent()).expect("the window")
}

fn opened<R>(read: impl FnOnce(&Workspace) -> R) -> R {
    inspect(|state| read(state.model().workspace.as_ref().expect("a folder is open")))
        .expect("the window")
}

/// How many files the tree lists.
fn files() -> usize {
    inspect(|state| {
        state
            .tree()
            .entries
            .iter()
            .filter(|entry| !entry.is_dir)
            .count()
    })
    .expect("the window")
}

fn packed<R>(read: impl FnOnce(&just_texture_packer::core::pipeline::Packed) -> R) -> Option<R> {
    inspect(|state| {
        state
            .model()
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.packed.as_ref())
            .map(read)
    })
    .expect("the window")
}

fn status() -> (StatusKind, String, String) {
    inspect(|state| {
        let status = &state.model().status;
        (status.kind, status.message.clone(), status.details.clone())
    })
    .expect("the window")
}

/// Where the middle of a sprite is, in the coordinates of the window.
fn point_of(frame: usize) -> [f32; 2] {
    inspect(|state| state.frame_center(frame))
        .flatten()
        .expect("the sprite on the page")
}

fn picture(session: &Session, step: &str) {
    let Some(folder) = std::env::var_os(PICTURES) else {
        return;
    };
    std::fs::create_dir_all(&folder).expect("the pictures folder");
    let path = PathBuf::from(folder).join(format!("{step}.png"));
    session.snapshot(&path).expect("a picture of the window");
}
