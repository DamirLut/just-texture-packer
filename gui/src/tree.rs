//! The tree on the left: the open folder, folder by folder and file by file.

use std::path::Path;

use just_texture_packer::config::load::CONFIG_CANDIDATES;
use raven::Rid;

use crate::ffi;
use crate::model::Model;

/// A row of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub item: Rid,
    /// The path inside the open folder; a folder row has the path of the folder.
    pub rel: String,
    pub is_dir: bool,
}

#[derive(Default)]
pub struct Tree {
    /// The folder the rows were made for; another one makes them anew.
    folder: Option<std::path::PathBuf>,
    pub entries: Vec<Entry>,
    /// The row the preview pointed at; its highlight is managed by hand.
    pointed: Option<Rid>,
}

impl Tree {
    /// Brings the rows in line with the open folder and marks the files the pack used.
    pub fn show(&mut self, tree: Rid, model: &Model) {
        let Some(workspace) = &model.workspace else {
            return;
        };
        if self.folder.as_deref() != Some(workspace.root.as_path()) {
            self.entries.clear();
            self.pointed = None;
            ffi::tree_clear(tree);
            // The rows the preview points at are highlighted by hand: the selection of
            // one paints in the multi mode without folding anything open.
            ffi::tree_multi_select(tree);
            let folder_icon = ffi::icon("folder");
            let item = ffi::tree_add(tree, raven::R_INVALID_ID, &file_name(&workspace.root));
            ffi::tree_icon(item, folder_icon);
            self.entries.push(Entry {
                item,
                rel: String::new(),
                is_dir: true,
            });
            self.folder(tree, item, &workspace.root, "", 0);
            ffi::tree_expand(item);
            self.folder = Some(workspace.root.clone());
        }

        // A file the pack does not use is dimmed: wrong extension, excluded, a leftover.
        let color = ffi::theme_color(raven::R_COLOR_TEXT).with_alpha(0.42);
        for entry in &self.entries {
            let used = entry.is_dir
                || model
                    .workspace
                    .as_ref()
                    .and_then(|workspace| workspace.packed.as_ref())
                    .is_some_and(|packed| packed.sources.iter().any(|rel| rel == &entry.rel));
            ffi::tree_color(entry.item, (!used).then_some(color));
        }
    }

    /// Points at the row of the sprite's file: every folder above it unfolds, so the
    /// file itself is the row that highlights. The rel comes back.
    pub fn point_at(&mut self, tree: Rid, rel: &str) -> Option<String> {
        // The folders above the file, from the top down, so they open in order.
        let mut folders = Vec::new();
        let mut current = rel.to_string();
        while let Some((parent, _)) = current.rsplit_once('/') {
            folders.push(parent.to_string());
            current = parent.to_string();
        }
        folders.reverse();
        for folder in folders {
            if let Some(entry) = self
                .entries
                .iter()
                .find(|entry| entry.is_dir && entry.rel == folder)
            {
                ffi::tree_item_set_expanded(entry.item, true);
            }
        }
        self.clear_point(tree);
        let item = self
            .entries
            .iter()
            .find(|entry| entry.rel == rel && !entry.is_dir)?
            .item;
        ffi::tree_item_set_selected(item, true);
        self.pointed = Some(item);
        Some(rel.to_string())
    }

    /// Takes the hand-made highlight of a row away, with the selection of the tree.
    pub fn clear_point(&mut self, tree: Rid) {
        if let Some(previous) = self.pointed.take() {
            ffi::tree_item_set_selected(previous, false);
        }
        ffi::tree_clear_selection(tree);
    }

    /// Every selected row, top to bottom.
    pub fn selected_rels(&self, tree: Rid) -> Vec<String> {
        ffi::tree_selection(tree)
            .into_iter()
            .filter_map(|item| {
                self.entries
                    .iter()
                    .find(|entry| entry.item == item)
                    .map(|entry| entry.rel.clone())
            })
            .collect()
    }

    /// The paths of every file row, for the frame lookups of the model.
    pub fn files(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| !entry.is_dir)
            .map(|entry| entry.rel.clone())
            .collect()
    }

    /// The folder a drop lands in: the row under the pointer, or the open folder itself.
    pub fn folder_at(&self, tree: Rid, at: [f32; 2]) -> String {
        let [x, y, width, height] = ffi::widget_rect(tree);
        if at[0] < x || at[0] >= x + width || at[1] < y || at[1] >= y + height {
            return String::new();
        }
        let item = unsafe { raven::Rtree_view_get_item_at(tree, at[0] - x, at[1] - y) };
        match self.entries.iter().find(|entry| entry.item == item) {
            Some(Entry {
                rel, is_dir: true, ..
            }) => rel.clone(),
            Some(Entry { rel, .. }) => rel
                .rsplit_once('/')
                .map_or(String::new(), |(dir, _)| dir.to_string()),
            None => String::new(),
        }
    }

    /// The path inside the open folder a row stands for; folders count, and the root
    /// row (the empty path) stands for everything.
    pub fn selected(&self, item: Rid) -> Option<String> {
        self.entries
            .iter()
            .find(|entry| entry.item == item)
            .map(|entry| entry.rel.clone())
    }

    /// The row of a folder, for a test that drops onto it.
    pub fn folder_row(&self, rel: &str) -> Option<Rid> {
        self.entries
            .iter()
            .find(|entry| entry.is_dir && entry.rel == rel)
            .map(|entry| entry.item)
    }

    fn folder(&mut self, tree: Rid, item: Rid, path: &Path, rel: &str, depth: usize) {
        let Ok(read) = std::fs::read_dir(path) else {
            return;
        };
        let mut folders = Vec::new();
        let mut files = Vec::new();
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // Hidden entries are never packed, so they are not listed either; neither is
            // the config file, which lives in the form of the window.
            if name.starts_with('.') || CONFIG_CANDIDATES.contains(&name.as_str()) {
                continue;
            }
            let child_rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push((name, entry.path(), child_rel));
            } else {
                files.push((name, entry.path(), child_rel));
            }
        }
        folders.sort_by_key(|(name, _, _)| name.to_lowercase());
        files.sort_by_key(|(name, _, _)| name.to_lowercase());

        let folder_icon = ffi::icon("folder");
        for (name, child_path, child_rel) in folders {
            let child = ffi::tree_add(tree, item, &name);
            ffi::tree_icon(child, folder_icon);
            self.entries.push(Entry {
                item: child,
                rel: child_rel.clone(),
                is_dir: true,
            });
            // One level open: the shape of the folder shows at a glance.
            if depth == 0 {
                ffi::tree_expand(child);
            }
            self.folder(tree, child, &child_path, &child_rel, depth + 1);
        }
        let image_icon = ffi::icon("image");
        let other_icon = ffi::icon("file");
        for (name, child_path, child_rel) in files {
            let child = ffi::tree_add(tree, item, &name);
            let image = child_path.extension().is_some_and(|extension| {
                ["png", "jpg", "jpeg", "webp", "gif"]
                    .iter()
                    .any(|known| extension.eq_ignore_ascii_case(known))
            });
            ffi::tree_icon(child, if image { image_icon } else { other_icon });
            self.entries.push(Entry {
                item: child,
                rel: child_rel,
                is_dir: false,
            });
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}
