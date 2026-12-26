use std::path::{Path, PathBuf};

/// `path.resolve`: absolute paths are kept, relative ones are anchored at the working directory,
/// `.` and `..` are collapsed lexically.
pub fn resolve(path: &Path) -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    resolve_from(&cwd, path)
}

pub fn resolve_from(base: &Path, path: &Path) -> PathBuf {
    path_clean::clean(base.join(path))
}

/// Whether `child` lies strictly inside `parent`, judged lexically.
pub fn is_inside(parent: &Path, child: &Path) -> bool {
    let Some(relative) = pathdiff::diff_paths(child, parent) else {
        return false;
    };
    let relative = relative.to_string_lossy();
    let separator = std::path::MAIN_SEPARATOR;
    !relative.is_empty()
        && !relative.starts_with("..")
        && !relative.starts_with(separator)
        && !relative.contains(&format!("..{separator}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_collapses_dot_segments() {
        assert_eq!(
            resolve_from(Path::new("/base"), Path::new("a/../b")),
            PathBuf::from("/base/b")
        );
        assert_eq!(
            resolve_from(Path::new("/base"), Path::new("/abs/./x")),
            PathBuf::from("/abs/x")
        );
    }

    #[test]
    fn is_inside_excludes_the_parent_itself_and_siblings() {
        assert!(is_inside(Path::new("/a/b"), Path::new("/a/b/c/d")));
        assert!(!is_inside(Path::new("/a/b"), Path::new("/a/b")));
        assert!(!is_inside(Path::new("/a/b"), Path::new("/a/bc")));
        assert!(!is_inside(Path::new("/a/b"), Path::new("/a")));
    }
}
