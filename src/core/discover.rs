use std::collections::HashSet;
use std::path::Path;

use globset::{Glob, GlobSet, GlobSetBuilder};
use walkdir::WalkDir;

use super::errors::JtpError;
use crate::utils::name::base_name;
use crate::utils::paths::is_inside;

pub struct DiscoverOptions<'a> {
    pub root_dir: &'a Path,
    pub include: &'a [String],
    pub exclude: &'a [String],
    /// Absolute path of the output dir; when it lies inside the input tree its files are never input.
    pub output_dir: &'a Path,
    /// Base name of generated pages and manifests, e.g. `atlas`.
    pub output_name: &'a str,
}

/// Scans the input root and returns a deterministic, sorted list of relative POSIX paths.
pub fn discover_files(options: &DiscoverOptions) -> Result<Vec<String>, JtpError> {
    let root = crate::utils::paths::resolve(options.root_dir);
    let output_dir = crate::utils::paths::resolve(options.output_dir);
    let compile = |pattern: &str| {
        Glob::new(pattern)
            .map_err(|error| JtpError::config(format!("Invalid pattern \"{pattern}\": {error}")))
    };

    let mut excluded = GlobSetBuilder::new();
    for pattern in options
        .exclude
        .iter()
        .flat_map(|pattern| expand_braces(pattern))
    {
        excluded.add(compile(&pattern)?);
    }
    let exclude: GlobSet = excluded
        .build()
        .map_err(|error| JtpError::config(format!("Invalid exclude patterns: {error}")))?;
    let mut include = GlobSetBuilder::new();
    for pattern in options
        .include
        .iter()
        .flat_map(|pattern| expand_braces(pattern))
    {
        include.add(compile(&pattern)?);
    }
    let include: GlobSet = include
        .build()
        .map_err(|error| JtpError::config(format!("Invalid include patterns: {error}")))?;

    // Only an output dir nested in the input tree shadows sources; when it is the input root
    // itself (the default) the generated artifacts are filtered by name instead.
    let output_nested = is_inside(&root, &output_dir);
    let mut found: HashSet<String> = HashSet::new();
    let walker = WalkDir::new(&root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| entry.depth() == 0 || !is_hidden(entry.file_name()));

    for entry in walker {
        let entry = entry.map_err(|error| {
            JtpError::output(format!("Cannot scan {}: {error}", root.display()))
        })?;
        if !is_file(entry.path()) {
            continue;
        }
        let rel = to_posix_path(entry.path().strip_prefix(&root).unwrap_or(entry.path()));
        if !include.is_match(rel.as_str()) || found.contains(&rel) {
            continue;
        }
        if exclude.is_match(rel.as_str()) {
            continue;
        }
        let abs = root.join(&rel);
        if output_nested && (is_inside(&output_dir, &abs) || abs == output_dir) {
            continue;
        }
        if is_generated_artifact(&rel, options.output_name) {
            continue;
        }
        found.insert(rel);
    }

    let mut files: Vec<String> = found.into_iter().collect();
    files.sort();
    Ok(files)
}

fn is_hidden(name: &std::ffi::OsStr) -> bool {
    name.to_string_lossy().starts_with('.')
}

fn is_file(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|info| info.is_file())
        .unwrap_or(false)
}

pub fn to_posix_path(path: &Path) -> String {
    let mut text = path.to_string_lossy().into_owned();
    if std::path::MAIN_SEPARATOR != '/' {
        text = text.replace(std::path::MAIN_SEPARATOR, "/");
    }
    text
}

/// Skips pages produced by a previous run (`atlas.png`, `atlas-2.png`, `atlas.json`, …).
fn is_generated_artifact(rel: &str, name: &str) -> bool {
    let base = base_name(rel);
    let ext = match base.rfind('.') {
        Some(dot) => base[dot..].to_lowercase(),
        None => base
            .chars()
            .next_back()
            .map(|last| last.to_string())
            .unwrap_or_default(),
    };
    if ![".png", ".webp", ".json", ".atlas"].contains(&ext.as_str()) {
        return false;
    }
    let stem = &base[..base.len() - ext.len()];
    if stem == name {
        return true;
    }
    stem.strip_prefix(name).is_some_and(|rest| {
        rest.starts_with('-')
            && rest.len() > 1
            && rest[1..].bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// Expands `{a,b}` alternations.
pub fn expand_braces(pattern: &str) -> Vec<String> {
    let Some(start) = pattern.find('{') else {
        return vec![pattern.to_string()];
    };
    let mut depth = 0isize;
    let mut end = None;
    for (offset, ch) in pattern[start..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(start + offset);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(end) = end else {
        return vec![pattern.to_string()];
    };

    let (prefix, suffix) = (&pattern[..start], &pattern[end + 1..]);
    let mut parts = Vec::new();
    let mut buffer = String::new();
    depth = 0;
    for ch in pattern[start + 1..end].chars() {
        match ch {
            '{' => {
                depth += 1;
                buffer.push(ch);
            }
            '}' => {
                depth -= 1;
                buffer.push(ch);
            }
            ',' if depth == 0 => parts.push(std::mem::take(&mut buffer)),
            _ => buffer.push(ch),
        }
    }
    parts.push(buffer);

    parts
        .into_iter()
        .flat_map(|part| expand_braces(&format!("{prefix}{part}{suffix}")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_brace_alternations() {
        assert_eq!(expand_braces("**/*.png"), ["**/*.png"]);
        assert_eq!(expand_braces("**/*.{jpg,png}"), ["**/*.jpg", "**/*.png"]);
        assert_eq!(
            expand_braces("a/{b,c}/d.{e,f}"),
            ["a/b/d.e", "a/b/d.f", "a/c/d.e", "a/c/d.f"]
        );
        assert_eq!(expand_braces("a/{b"), ["a/{b"]);
        assert_eq!(expand_braces("a/{b{1,2},c}"), ["a/b1", "a/b2", "a/c"]);
    }

    #[test]
    fn generated_artifacts_are_recognized_by_name() {
        assert!(is_generated_artifact("atlas.png", "atlas"));
        assert!(is_generated_artifact("atlas-12.json", "atlas"));
        assert!(is_generated_artifact("deep/atlas-2.webp", "atlas"));
        assert!(!is_generated_artifact("atlas-x.png", "atlas"));
        assert!(!is_generated_artifact("atlas2.png", "atlas"));
        assert!(!is_generated_artifact("atlas.txt", "atlas"));
        assert!(!is_generated_artifact("hero.png", "atlas"));
    }
}
