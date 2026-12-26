//! The tree on the left: the open folder, then every extra input, file by file.

use std::path::Path;

use raven::Rid;

use just_texture_packer::core::pipeline::PackedSource;

use crate::ffi;
use crate::model::Model;

/// A row that stands for a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub item: Rid,
    pub input: usize,
    /// The file inside its input.
    pub rel: String,
}

#[derive(Default)]
pub struct Tree {
    /// The roots the rows were made for; another set makes them anew.
    roots: Vec<(std::path::PathBuf, String)>,
    pub entries: Vec<Entry>,
}

impl Tree {
    /// Brings the rows in line with the open folder and marks the files the pack used.
    pub fn show(&mut self, tree: Rid, model: &Model) {
        let Some(workspace) = &model.workspace else {
            return;
        };
        let roots = workspace.tree_roots();
        if roots != self.roots {
            self.entries.clear();
            ffi::tree_clear(tree);
            let folder = ffi::icon("folder");
            for (input, (path, _)) in roots.iter().enumerate() {
                let name = file_name(path);
                let item = ffi::tree_add(tree, raven::R_INVALID_ID, &name);
                ffi::tree_icon(item, folder);
                if path.is_dir() {
                    self.folder(tree, item, input, path, "", 0);
                    ffi::tree_expand(item);
                } else {
                    self.entries.push(Entry {
                        item,
                        input,
                        rel: name,
                    });
                }
            }
            self.roots = roots;
        }

        // A file the pack does not use is dimmed: wrong extension, excluded, a leftover.
        let packed: Vec<(usize, &str)> = workspace
            .packed
            .iter()
            .flat_map(|packed| packed.sources.iter())
            .map(|source| (source.input, source.rel.as_str()))
            .collect();
        let color = ffi::theme_color(raven::R_COLOR_TEXT).with_alpha(0.42);
        for entry in &self.entries {
            let used = packed.contains(&(entry.input, entry.rel.as_str()));
            ffi::tree_color(entry.item, (!used).then_some(color));
        }
    }

    /// The open folder and every extra input.
    pub fn roots(&self) -> usize {
        self.roots.len()
    }

    pub fn source(&self, item: Rid) -> Option<PackedSource> {
        self.entries
            .iter()
            .find(|entry| entry.item == item)
            .map(|entry| PackedSource {
                input: entry.input,
                rel: entry.rel.clone(),
            })
    }

    fn folder(
        &mut self,
        tree: Rid,
        parent: Rid,
        input: usize,
        path: &Path,
        prefix: &str,
        depth: usize,
    ) {
        let mut folders = Vec::new();
        let mut files = Vec::new();
        let Ok(read) = std::fs::read_dir(path) else {
            return;
        };
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // Hidden entries are never packed, so they are not listed either.
            if name.starts_with('.') {
                continue;
            }
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push((name, entry.path(), rel));
            } else {
                files.push((name, entry.path(), rel));
            }
        }
        folders.sort_by_key(|(name, _, _)| name.to_lowercase());
        files.sort_by_key(|(name, _, _)| name.to_lowercase());

        let icon = ffi::icon("folder");
        for (name, path, rel) in folders {
            let item = ffi::tree_add(tree, parent, &name);
            ffi::tree_icon(item, icon);
            // One level open: the shape of the folder shows at a glance.
            if depth == 0 {
                ffi::tree_expand(item);
            }
            self.folder(tree, item, input, &path, &rel, depth + 1);
        }
        for (name, path, rel) in files {
            let item = ffi::tree_add(tree, parent, &name);
            ffi::tree_icon(item, image_or_file(&path));
            self.entries.push(Entry { item, input, rel });
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn image_or_file(path: &Path) -> Rid {
    let image = path.extension().is_some_and(|ext| {
        ["png", "jpg", "jpeg", "webp", "gif"]
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    });
    ffi::icon(if image { "image" } else { "file" })
}
