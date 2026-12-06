//! Whether a folder holds files a download did not write: a torrent added into a folder that
//! already has other files must not take them for its own.

use std::path::{Path, PathBuf};

fn trim_trailing_sep(p: &Path) -> PathBuf {
    p.components().collect()
}

/// Whether `dir` already exists on disk and contains at least one entry.
pub fn folder_has_any_entries(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut rd| rd.next().is_some())
}

/// Whether `dir` holds any file or subfolder outside `allowed_files` (files this download wrote
/// or that belong to its torrent manifest).
pub fn folder_has_untracked_files(dir: &Path, allowed_files: &[PathBuf]) -> bool {
    use std::collections::HashSet;
    if !dir.exists() {
        return false;
    }
    let root = std::fs::canonicalize(dir).unwrap_or_else(|_| trim_trailing_sep(dir));
    let mut allowed = HashSet::with_capacity(allowed_files.len());
    let mut allowed_dirs = HashSet::new();
    allowed_dirs.insert(root.clone());
    for f in allowed_files {
        let norm = std::fs::canonicalize(f).unwrap_or_else(|_| trim_trailing_sep(f));
        let mut anc = norm.parent();
        while let Some(d) = anc {
            if d == root || !d.starts_with(&root) {
                break;
            }
            if !allowed_dirs.insert(d.to_path_buf()) {
                break;
            }
            anc = d.parent();
        }
        allowed.insert(norm);
    }

    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            return cur.exists();
        };
        for entry in rd {
            let Ok(entry) = entry else {
                return true;
            };
            let Ok(ft) = entry.file_type() else {
                return true;
            };
            let path = entry.path();
            let norm = std::fs::canonicalize(&path).unwrap_or_else(|_| trim_trailing_sep(&path));
            if ft.is_dir() {
                if !allowed_dirs.contains(&norm) {
                    return true;
                }
                stack.push(path);
            } else if !allowed.contains(&norm) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_untracked_files_and_subfolders_inside_download_folder() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("pack");
        let sub = folder.join("part1");
        std::fs::create_dir_all(&sub).unwrap();
        let a = folder.join("01.jpg");
        let b = sub.join("02.jpg");
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();

        let allowed = vec![a.clone(), b.clone()];
        assert!(!folder_has_untracked_files(&folder, &allowed));

        let extra_dir = folder.join("unrelated_empty_dir");
        std::fs::create_dir(&extra_dir).unwrap();
        assert!(folder_has_untracked_files(&folder, &allowed));
        std::fs::remove_dir(&extra_dir).unwrap();

        let foreign = folder.join("leftover_from_removed_download.png");
        std::fs::write(&foreign, b"x").unwrap();
        assert!(folder_has_untracked_files(&folder, &allowed));
    }
}
